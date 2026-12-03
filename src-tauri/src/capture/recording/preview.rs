use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    sync::atomic::{AtomicUsize, Ordering},
};

use tauri::{
    AppHandle, Manager, UriSchemeContext, UriSchemeResponder, Wry, async_runtime,
    http::{
        HeaderMap, HeaderValue, Method, Request, Response, StatusCode, Uri,
        header::{
            ACCEPT_RANGES, ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_EXPOSE_HEADERS, ALLOW,
            CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ORIGIN, RANGE, VARY,
            X_CONTENT_TYPE_OPTIONS,
        },
        request::Parts,
        response::Builder,
    },
};

use super::{
    Recorder,
    files::{Clip, MAX_CLIP_BYTES},
};

pub(crate) const SCHEME: &str = "recording-preview";
const APP_ORIGIN: &str = "http://tauri.localhost";
const MAX_RANGE_BYTES: u64 = 1000 * 1024;
const MAX_PENDING_RESPONSES: usize = 8;
static PENDING_RESPONSES: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn url(id: &str) -> String {
    format!("http://{SCHEME}.localhost/{id}")
}

fn recording_id(uri: &Uri) -> Option<&str> {
    if uri.scheme_str() != Some(SCHEME)
        || uri.authority().map(|authority| authority.as_str()) != Some("localhost")
        || uri.query().is_some()
    {
        return None;
    }
    let id = uri.path().strip_prefix('/')?;
    let serial = id.strip_prefix("record-")?;
    (matches!(serial.as_bytes().first(), Some(b'1'..=b'9')) && decimal(serial).is_some())
        .then_some(id)
}

fn expected_origin(app: &AppHandle) -> Option<HeaderValue> {
    if tauri::is_dev()
        && let Some(dev_url) = app.config().build.dev_url.as_ref()
    {
        if !matches!(dev_url.scheme(), "http" | "https") {
            return None;
        }
        return HeaderValue::from_str(&dev_url.origin().ascii_serialization()).ok();
    }
    Some(HeaderValue::from_static(APP_ORIGIN))
}

fn matches_origin(headers: &HeaderMap, expected: &HeaderValue) -> bool {
    let values = headers.get_all(ORIGIN);
    let mut origins = values.iter();
    origins.next() == Some(expected) && origins.next().is_none()
}

fn current_page_matches(app: &AppHandle, owner: &str, origin: &HeaderValue) -> bool {
    app.get_webview_window(owner)
        .and_then(|window| window.url().ok())
        .is_some_and(|url| url.origin().ascii_serialization().as_bytes() == origin.as_bytes())
}

struct PendingResponse;

impl PendingResponse {
    fn acquire() -> Option<Self> {
        let mut count = PENDING_RESPONSES.load(Ordering::Relaxed);
        while count < MAX_PENDING_RESPONSES {
            match PENDING_RESPONSES.compare_exchange_weak(
                count,
                count + 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Some(Self),
                Err(current) => count = current,
            }
        }
        None
    }
}

impl Drop for PendingResponse {
    fn drop(&mut self) {
        PENDING_RESPONSES.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(crate) fn respond(
    context: UriSchemeContext<'_, Wry>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let (request, _) = request.into_parts();
    let app = context.app_handle();
    let Some(origin) =
        expected_origin(app).filter(|origin| matches_origin(&request.headers, origin))
    else {
        responder.respond(empty(None, StatusCode::FORBIDDEN));
        return;
    };
    if !matches!(request.method, Method::GET | Method::HEAD) {
        responder.respond(with_body(
            base(Some(&origin), StatusCode::METHOD_NOT_ALLOWED)
                .header(ALLOW, "GET, HEAD")
                .header(CONTENT_LENGTH, 0),
            Vec::new(),
        ));
        return;
    }
    let Some(id) = recording_id(&request.uri) else {
        responder.respond(empty(Some(&origin), StatusCode::NOT_FOUND));
        return;
    };
    let owner = context.webview_label();
    let Ok(clip) = app.state::<Recorder>().preview_clip(owner, id) else {
        responder.respond(empty(Some(&origin), StatusCode::NOT_FOUND));
        return;
    };
    let Some(pending) = PendingResponse::acquire() else {
        responder.respond(empty(Some(&origin), StatusCode::SERVICE_UNAVAILABLE));
        return;
    };
    let app = app.clone();
    let owner = owner.to_owned();
    let id = id.to_owned();
    drop(async_runtime::spawn_blocking(move || {
        let response = read_clip(&request, &origin, &clip)
            .unwrap_or_else(|_| empty(Some(&origin), StatusCode::INTERNAL_SERVER_ERROR));
        let current_app = app.clone();
        let _ = app.run_on_main_thread(move || {
            let authorized = current_page_matches(&current_app, &owner, &origin)
                && current_app
                    .state::<Recorder>()
                    .preview_clip(&owner, &id)
                    .is_ok();
            responder.respond(if authorized {
                response
            } else {
                empty(Some(&origin), StatusCode::NOT_FOUND)
            });
            drop(pending);
        });
    }));
}

fn base(origin: Option<&HeaderValue>, status: StatusCode) -> Builder {
    let response = Response::builder()
        .status(status)
        .header(CACHE_CONTROL, "no-store")
        .header(VARY, "Origin")
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(origin) = origin {
        response.header(ACCESS_CONTROL_ALLOW_ORIGIN, origin)
    } else {
        response
    }
}

fn with_body(response: Builder, body: Vec<u8>) -> Response<Vec<u8>> {
    response.body(body).expect("录屏预览响应头有效")
}

fn empty(origin: Option<&HeaderValue>, status: StatusCode) -> Response<Vec<u8>> {
    with_body(base(origin, status).header(CONTENT_LENGTH, 0), Vec::new())
}

fn media(origin: &HeaderValue, status: StatusCode) -> Builder {
    base(Some(origin), status)
        .header(CONTENT_TYPE, "video/mp4")
        .header(ACCEPT_RANGES, "bytes")
        .header(
            ACCESS_CONTROL_EXPOSE_HEADERS,
            "Accept-Ranges, Content-Range",
        )
}

#[derive(Debug, Eq, PartialEq)]
struct ByteRange {
    start: u64,
    end: u64,
}

fn decimal(value: &str) -> Option<u64> {
    if value.is_empty() || !value.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn parse_range(value: &str, length: u64) -> Option<ByteRange> {
    let final_byte = length.checked_sub(1)?;
    let (unit, offsets) = value.trim_matches([' ', '\t']).split_once('=')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (first, last) = offsets.split_once('-')?;
    let (start, end) = if first.is_empty() {
        let suffix = decimal(last)?.min(MAX_RANGE_BYTES);
        (length.saturating_sub(suffix), final_byte)
    } else {
        let start = decimal(first)?;
        let end = if last.is_empty() {
            final_byte
        } else {
            decimal(last)?.min(final_byte)
        };
        (start, end.min(start.saturating_add(MAX_RANGE_BYTES - 1)))
    };
    (start <= end).then_some(ByteRange { start, end })
}

fn read_clip(request: &Parts, origin: &HeaderValue, clip: &Clip) -> io::Result<Response<Vec<u8>>> {
    let mut file = File::open(clip.path())?;
    let length = file.metadata()?.len();
    if length == 0 || length > MAX_CLIP_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    read_media(request, origin, &mut file, length)
}

fn read_media(
    request: &Parts,
    origin: &HeaderValue,
    reader: &mut (impl Read + Seek),
    length: u64,
) -> io::Result<Response<Vec<u8>>> {
    if request.method == Method::HEAD {
        let response = media(origin, StatusCode::OK).header(CONTENT_LENGTH, length);
        return Ok(with_body(response, Vec::new()));
    }

    let values = request.headers.get_all(RANGE);
    let mut ranges = values.iter();
    let (start, count, response) = if let Some(range) = ranges.next() {
        let range = range
            .to_str()
            .ok()
            .filter(|_| ranges.next().is_none())
            .and_then(|range| parse_range(range, length));
        let Some(ByteRange { start, end }) = range else {
            let response = media(origin, StatusCode::RANGE_NOT_SATISFIABLE)
                .header(CONTENT_RANGE, format!("bytes */{length}"))
                .header(CONTENT_LENGTH, 0);
            return Ok(with_body(response, Vec::new()));
        };
        let response = media(origin, StatusCode::PARTIAL_CONTENT)
            .header(CONTENT_RANGE, format!("bytes {start}-{end}/{length}"));
        (start, end - start + 1, response)
    } else if length <= MAX_RANGE_BYTES {
        (0, length, media(origin, StatusCode::OK))
    } else {
        let response = media(origin, StatusCode::BAD_REQUEST).header(CONTENT_LENGTH, 0);
        return Ok(with_body(response, Vec::new()));
    };

    let mut bytes = vec![0; count as usize];
    reader.seek(SeekFrom::Start(start))?;
    reader.read_exact(&mut bytes)?;
    Ok(with_body(response.header(CONTENT_LENGTH, count), bytes))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn accepts_only_canonical_recording_paths() {
        assert_eq!(
            url("record-8"),
            "http://recording-preview.localhost/record-8"
        );
        for id in ["record-1", "record-18446744073709551615"] {
            assert_eq!(
                recording_id(&format!("{SCHEME}://localhost/{id}").parse().unwrap()),
                Some(id),
            );
        }
        for invalid in [
            "recording-preview://localhost:80/record-1",
            "recording-preview://other/record-1",
            "http://localhost/record-1",
            "recording-preview://localhost/record-1?extra=1",
            "recording-preview://localhost/record-01",
            "recording-preview://localhost/record-0",
            "recording-preview://localhost/record-18446744073709551616",
            "recording-preview://localhost/record-%31",
            "recording-preview://localhost/record-1/",
            "recording-preview://localhost/capture/../record-1",
            "recording-preview://localhost/record-1.mp4",
        ] {
            assert_eq!(recording_id(&invalid.parse().unwrap()), None, "{invalid}");
        }
    }

    #[test]
    fn requires_one_exact_origin_header() {
        let expected = HeaderValue::from_static(APP_ORIGIN);
        let mut headers = HeaderMap::new();
        assert!(!matches_origin(&headers, &expected));
        for invalid in [
            "null",
            "http://tauri.localhost:1420",
            "http://tauri.localhost.evil",
        ] {
            headers.insert(ORIGIN, HeaderValue::from_static(invalid));
            assert!(!matches_origin(&headers, &expected));
        }
        headers.insert(ORIGIN, expected.clone());
        assert!(matches_origin(&headers, &expected));
        headers.append(ORIGIN, expected.clone());
        assert!(!matches_origin(&headers, &expected));
    }

    #[test]
    fn bounds_media_requests_and_preserves_suffix_end() {
        let length = MAX_RANGE_BYTES * 3;
        assert_eq!(
            parse_range("bytes=0-", length),
            Some(ByteRange {
                start: 0,
                end: MAX_RANGE_BYTES - 1
            }),
        );
        let start = MAX_RANGE_BYTES;
        assert_eq!(
            parse_range(&format!("bytes={start}-{}", u64::MAX), length),
            Some(ByteRange {
                start,
                end: MAX_RANGE_BYTES * 2 - 1
            }),
        );
        assert_eq!(
            parse_range(&format!("bytes=-{}", u64::MAX), length),
            Some(ByteRange {
                start: MAX_RANGE_BYTES * 2,
                end: length - 1
            }),
        );
        assert_eq!(
            parse_range("bytes=-8", 4),
            Some(ByteRange { start: 0, end: 3 })
        );
    }

    fn request(method: Method, ranges: &[&str]) -> Parts {
        let mut request = Request::builder().method(method);
        for range in ranges {
            request = request.header(RANGE, *range);
        }
        request.body(()).unwrap().into_parts().0
    }

    #[test]
    fn serves_exact_media_bytes_and_uncached_metadata() {
        let origin = HeaderValue::from_static(APP_ORIGIN);
        let mut cursor = Cursor::new(b"test media");
        let part = read_media(
            &request(Method::GET, &["bytes=5-7"]),
            &origin,
            &mut cursor,
            10,
        )
        .unwrap();
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.body(), b"med");
        assert_eq!(part.headers()[CONTENT_LENGTH], "3");
        assert_eq!(part.headers()[CONTENT_RANGE], "bytes 5-7/10");
        assert_eq!(part.headers()[CONTENT_TYPE], "video/mp4");
        assert_eq!(part.headers()[ACCEPT_RANGES], "bytes");
        assert_eq!(part.headers()[CACHE_CONTROL], "no-store");
        assert_eq!(part.headers()[ACCESS_CONTROL_ALLOW_ORIGIN], origin);
        let full = read_media(&request(Method::GET, &[]), &origin, &mut cursor, 10).unwrap();
        assert_eq!(full.status(), StatusCode::OK);
        assert_eq!(full.body(), b"test media");
    }

    #[test]
    fn rejects_invalid_or_multiple_ranges_with_the_size_only() {
        let origin = HeaderValue::from_static(APP_ORIGIN);
        let mut cursor = Cursor::new([]);
        for ranges in [
            &["bytes=10-"][..],
            &["bytes=7-3"],
            &["bytes=-0"],
            &["bytes=+1-"],
            &["bytes=18446744073709551616-"],
            &["items=0-2"],
            &["bytes=1-2,4-5"],
            &["bytes=1-2", "bytes=4-5"],
        ] {
            let response =
                read_media(&request(Method::GET, ranges), &origin, &mut cursor, 10).unwrap();
            assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
            assert_eq!(response.headers()[CONTENT_RANGE], "bytes */10");
            assert!(response.body().is_empty());
        }
    }

    #[test]
    fn head_reports_length_without_reading_and_large_get_requires_range() {
        let origin = HeaderValue::from_static(APP_ORIGIN);
        let length = MAX_RANGE_BYTES + 1;
        let mut cursor = Cursor::new([]);
        let head = read_media(
            &request(Method::HEAD, &["bytes=0-"]),
            &origin,
            &mut cursor,
            length,
        )
        .unwrap();
        assert_eq!(head.status(), StatusCode::OK);
        assert_eq!(head.headers()[CONTENT_LENGTH], length.to_string());
        assert!(head.headers().get(CONTENT_RANGE).is_none());
        assert!(head.body().is_empty());
        let full = read_media(&request(Method::GET, &[]), &origin, &mut cursor, length).unwrap();
        assert_eq!(full.status(), StatusCode::BAD_REQUEST);
        assert!(full.body().is_empty());
    }
}
