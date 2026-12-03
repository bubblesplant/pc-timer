use std::{cmp::Reverse, collections::HashMap};

const MAX_ANCHOR_REPETITIONS: usize = 8;
const MIN_MATCHING_ANCHORS: usize = 5;
const MAX_CANDIDATES: usize = 16;
const MAX_MISMATCH_RATE: usize = 1_250;
const AMBIGUITY_MARGIN: usize = 100;

fn anchor_at(lines: &[u64], index: usize) -> [u64; 3] {
    [lines[index - 2], lines[index], lines[index + 2]]
}

fn anchors(lines: &[u64]) -> impl Iterator<Item = (usize, [u64; 3])> + '_ {
    lines.windows(5).enumerate().filter_map(|(index, window)| {
        let anchor = [window[0], window[2], window[4]];
        (anchor[0] != anchor[1] || anchor[1] != anchor[2]).then_some((index + 2, anchor))
    })
}

pub(super) fn mismatch_rate(previous: &[u64], current: &[u64]) -> usize {
    previous
        .iter()
        .zip(current)
        .filter(|(previous, current)| previous != current)
        .count()
        * 10_000
        / previous.len()
}

fn has_distinct_anchors(signatures: impl Iterator<Item = [u64; 3]>) -> bool {
    let mut matched = [[0; 3]; MIN_MATCHING_ANCHORS];
    let mut count = 0;
    for anchor in signatures {
        if matched[..count].contains(&anchor) {
            continue;
        }
        matched[count] = anchor;
        count += 1;
        if count == matched.len() {
            return true;
        }
    }
    false
}

fn has_distinct_matches(previous: &[u64], overlap: &[u64], shift: usize) -> bool {
    has_distinct_anchors(anchors(overlap).filter_map(|(index, anchor)| {
        (anchor == anchor_at(previous, index + shift) && anchor != anchor_at(previous, index))
            .then_some(anchor)
    }))
}

pub(super) fn stationary_prefix(previous: &[u64], current: &[u64]) -> usize {
    let length = previous
        .iter()
        .zip(current)
        .take_while(|(before, after)| before == after)
        .count();
    if has_distinct_anchors(anchors(&current[..length]).map(|(_, anchor)| anchor)) {
        length
    } else {
        0
    }
}

pub(super) fn estimate_forward(previous: &[u64], current: &[u64], prefix: usize) -> Option<usize> {
    let viewport = previous.len();
    let minimum_overlap = (viewport / 5).clamp(12, 160).min(viewport - 1);
    let previous = &previous[prefix..];
    let current = &current[prefix..];
    let length = previous.len();
    let max_shift = length.checked_sub(minimum_overlap)?;
    let mut old_positions = HashMap::<[u64; 3], Vec<usize>>::new();
    for (index, anchor) in anchors(previous) {
        let positions = old_positions.entry(anchor).or_default();
        if positions.len() <= MAX_ANCHOR_REPETITIONS {
            positions.push(index);
        }
    }
    let mut votes = vec![0_usize; max_shift + 1];
    for (index, anchor) in anchors(current) {
        if anchor == anchor_at(previous, index) {
            continue;
        }
        let Some(positions) = old_positions.get(&anchor) else {
            continue;
        };
        if positions.len() > MAX_ANCHOR_REPETITIONS {
            continue;
        }
        for &old_index in positions {
            if let Some(shift) = old_index.checked_sub(index)
                && let Some(vote) = votes.get_mut(shift)
            {
                *vote += 1;
            }
        }
    }
    let mut candidates = votes
        .into_iter()
        .enumerate()
        .skip(1)
        .filter(|(_, votes)| *votes >= MIN_MATCHING_ANCHORS)
        .collect::<Vec<_>>();
    if prefix != 0 && candidates.len() > MAX_CANDIDATES {
        return None;
    }
    candidates.sort_unstable_by_key(|&(shift, votes)| (Reverse(votes), shift));
    let mut scores = candidates
        .into_iter()
        .take(MAX_CANDIDATES)
        .filter_map(|(shift, votes)| {
            let overlap = &current[..length - shift];
            let score = mismatch_rate(&previous[shift..], overlap);
            let stationary = mismatch_rate(&previous[..overlap.len()], overlap);
            (score <= MAX_MISMATCH_RATE
                && score + AMBIGUITY_MARGIN < stationary
                && has_distinct_matches(previous, overlap, shift))
            .then_some((score, Reverse(votes), shift))
        })
        .collect::<Vec<_>>();
    scores.sort_unstable();
    let &(score, _, shift) = scores.first()?;
    scores
        .get(1)
        .is_none_or(|&(other, _, _)| other > score + AMBIGUITY_MARGIN)
        .then_some(shift)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_ambiguous_repeated_scroll_positions() {
        let previous = (0..80).map(|index| (index % 20) as u64).collect::<Vec<_>>();
        let current = (7..87).map(|index| (index % 20) as u64).collect::<Vec<_>>();
        assert_eq!(estimate_forward(&previous, &current, 0), None);
    }
}
