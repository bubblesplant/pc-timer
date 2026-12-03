use std::collections::BTreeMap;

use image::RgbaImage;

use super::{
    Axis,
    alignment::{estimate_forward, mismatch_rate, stationary_prefix},
};

const TARGET_BAND_WIDTH: u32 = 112;
const MAX_BANDS: u32 = 12;
const SAMPLES_PER_BAND: u32 = 24;
const STATIC_MISMATCH_RATE: usize = 175;
const MIN_EDGE_CONTRAST: i32 = 8;

#[derive(Clone)]
pub(super) struct Scanlines {
    pixels: Vec<Vec<u64>>,
    edges: Vec<Vec<u64>>,
}

impl Scanlines {
    pub(super) fn read(axis: Axis, frame: &RgbaImage) -> Self {
        let (cross, length) = axis.orient(frame.width(), frame.height());
        let margin = (cross / 12).min(8);
        let interior = cross - margin * 2;
        let bands = interior.div_ceil(TARGET_BAND_WIDTH).clamp(1, MAX_BANDS);
        let (pixels, edges) = (0..bands)
            .map(|band| {
                let begin = margin + band * interior / bands;
                let span = margin + (band + 1) * interior / bands - begin;
                let samples = span.min(SAMPLES_PER_BAND);
                let positions = (0..samples)
                    .map(|sample| begin + (2 * sample + 1) * span / (2 * samples))
                    .collect::<Vec<_>>();
                (0..length)
                    .map(|line| describe_line(axis, frame, &positions, line))
                    .unzip()
            })
            .unzip();
        Self { pixels, edges }
    }

    fn length(&self) -> usize {
        self.pixels[0].len()
    }
}

fn describe_line(axis: Axis, frame: &RgbaImage, positions: &[u32], line: u32) -> (u64, u64) {
    let mut pixel_hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut edge_signature = 0_u64;
    let mut previous_luma = None;
    for &position in positions {
        let (column, row) = axis.orient(position, line);
        let color = frame.get_pixel(column, row).0;
        pixel_hash =
            (pixel_hash ^ u64::from(u32::from_le_bytes(color))).wrapping_mul(0x0000_0100_0000_01b3);
        let [red, green, blue, _] = color.map(i32::from);
        let luma = (red * 77 + green * 150 + blue * 29) / 256;
        if let Some(previous) = previous_luma {
            let delta = luma - previous;
            let edge = if delta > MIN_EDGE_CONTRAST {
                1
            } else if delta < -MIN_EDGE_CONTRAST {
                2
            } else {
                0
            };
            edge_signature = (edge_signature << 2) | edge;
        }
        previous_luma = Some(luma);
    }
    (pixel_hash, edge_signature)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Alignment {
    Existing(u32),
    Forward(u32),
    Unmatched,
}

pub(super) struct Tracker {
    reference: Scanlines,
    stitched: Scanlines,
}

impl Tracker {
    pub(super) fn new(initial: Scanlines) -> Self {
        Self {
            stitched: initial.clone(),
            reference: initial,
        }
    }

    pub(super) fn frontier(&self) -> u32 {
        (self.stitched.length() - self.reference.length()) as u32
    }

    pub(super) fn align(&self, current: &Scanlines) -> Alignment {
        let frontier = self.frontier() as usize;
        let exact = locate_position(
            &self.reference.pixels,
            &self.stitched.pixels,
            &current.pixels,
            frontier,
        );
        let location = match exact {
            Location::Missing => {
                if self
                    .reference
                    .pixels
                    .iter()
                    .zip(&current.pixels)
                    .all(|(before, after)| mismatch_rate(before, after) <= STATIC_MISMATCH_RATE)
                {
                    Location::Found(frontier)
                } else {
                    locate_position(
                        &self.reference.edges,
                        &self.stitched.edges,
                        &current.edges,
                        frontier,
                    )
                }
            }
            exact => exact,
        };
        match location {
            Location::Found(offset) if offset <= frontier => Alignment::Existing(offset as u32),
            Location::Found(offset) => Alignment::Forward((offset - frontier) as u32),
            Location::Missing | Location::Ambiguous => Alignment::Unmatched,
        }
    }

    pub(super) fn extend(&mut self, current: Scanlines, shift: u32) {
        let tail = current.length() - shift as usize;
        for (stitched, band) in self
            .stitched
            .pixels
            .iter_mut()
            .chain(&mut self.stitched.edges)
            .zip(current.pixels.iter().chain(&current.edges))
        {
            stitched.extend_from_slice(&band[tail..]);
        }
        self.reference = current;
    }
}

fn locate_position(
    reference: &[Vec<u64>],
    stitched: &[Vec<u64>],
    current: &[Vec<u64>],
    frontier: usize,
) -> Location {
    let mut votes = BTreeMap::<usize, usize>::new();
    for ((before, history), after) in reference.iter().zip(stitched).zip(current) {
        if before == after {
            continue;
        }
        let prefix = stationary_prefix(before, after);
        let position = match locate_viewport(&history[prefix..], &after[prefix..]) {
            Location::Found(offset) => Some(offset),
            Location::Missing => {
                estimate_forward(before, after, prefix).map(|shift| frontier + shift)
            }
            Location::Ambiguous => None,
        };
        if let Some(offset) = position {
            *votes.entry(offset).or_default() += 1;
        }
    }

    let Some(best) = votes.values().copied().max() else {
        return Location::Missing;
    };
    let mut winners = votes
        .into_iter()
        .filter_map(|(offset, votes)| (votes == best).then_some(offset));
    match (winners.next(), winners.next()) {
        (Some(offset), None) => Location::Found(offset),
        (Some(_), Some(_)) => Location::Ambiguous,
        _ => Location::Missing,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Location {
    Found(usize),
    Missing,
    Ambiguous,
}

fn advance(view: &[u64], prefixes: &[usize], mut matched: usize, line: u64) -> usize {
    while matched > 0 && view[matched] != line {
        matched = prefixes[matched - 1];
    }
    matched + usize::from(view[matched] == line)
}

fn locate_viewport(stitched: &[u64], view: &[u64]) -> Location {
    if view.is_empty() || view.len() > stitched.len() {
        return Location::Missing;
    }
    if view.len() == stitched.len() {
        return if view == stitched {
            Location::Found(0)
        } else {
            Location::Missing
        };
    }
    let mut prefixes = vec![0; view.len()];
    let mut matched = 0;
    for (index, &line) in view.iter().enumerate().skip(1) {
        matched = advance(view, &prefixes, matched, line);
        prefixes[index] = matched;
    }

    let mut position = None;
    matched = 0;
    for (index, &line) in stitched.iter().enumerate() {
        matched = advance(view, &prefixes, matched, line);
        if matched == view.len() {
            if position.is_some() {
                return Location::Ambiguous;
            }
            position = Some(index + 1 - view.len());
            matched = prefixes[matched - 1];
        }
    }
    position.map_or(Location::Missing, Location::Found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_a_unique_exact_viewport() {
        assert_eq!(
            locate_viewport(&[1, 2, 1, 2, 1, 2], &[1, 2, 1]),
            Location::Ambiguous
        );
        assert_eq!(
            locate_viewport(&[1, 2, 1, 2, 1, 2], &[2, 1, 2, 1]),
            Location::Found(1)
        );
        assert_eq!(
            locate_viewport(&[1, 2, 1, 2, 1, 2], &[1, 1, 2]),
            Location::Missing
        );
    }

    #[test]
    fn a_moving_scroll_thumb_does_not_advance_stationary_content() {
        let content = (100..180).collect::<Vec<u64>>();
        let thumb = |top| {
            (0..80)
                .map(|row| u64::from((top..top + 16).contains(&row)))
                .collect()
        };
        let scanlines = |top| Scanlines {
            pixels: vec![content.clone(), thumb(top)],
            edges: vec![content.clone(), thumb(top)],
        };
        let tracker = Tracker::new(scanlines(38));
        assert_eq!(tracker.align(&scanlines(28)), Alignment::Unmatched);
    }
}
