//! Selecting in a list as After Effects does: a click selects a row, with Cmd / Ctrl it goes in or
//! out, with Shift all from the one clicked last to this one are selected, in the order they are
//! seen in, with both besides what is selected already. Shift and Up / Down go on from the end
//! that was reached.

/// Where the ranges of a list's selection begin and end.
#[derive(Clone, Debug)]
pub(crate) struct Picks<T> {
    /// The row clicked last without Shift, and the last one at all.
    ends: Option<(T, T)>,
    /// The selection it left: another one is somebody else's (an import, Select All).
    left: Vec<T>,
}

impl<T> Default for Picks<T> {
    fn default() -> Self {
        Self {
            ends: None,
            left: Vec::new(),
        }
    }
}

impl<T: Clone + PartialEq> Picks<T> {
    /// The rows ranges go on from, where both are seen (not in a closed folder, not left out
    /// by a search).
    fn ends(&self, selected: &[T], shown: &[T]) -> Option<(usize, usize)> {
        let at = |row: &T| shown.iter().position(|r| r == row);
        let same =
            self.left.len() == selected.len() && selected.iter().all(|row| self.left.contains(row));
        let own = self.ends.as_ref().filter(|_| same);
        let own = own.and_then(|(from, to)| Some((at(from)?, at(to)?)));
        own.or_else(|| {
            let mut rows = (0..shown.len()).filter(|i| selected.contains(&shown[*i]));
            let first = rows.next()?;
            Some((first, rows.next_back().unwrap_or(first)))
        })
    }

    /// A click on `row` of the rows `shown`.
    pub(crate) fn click(
        &mut self,
        selected: &mut Vec<T>,
        shown: &[T],
        row: &T,
        mods: egui::Modifiers,
    ) {
        let range = (mods.shift)
            .then(|| {
                let (from, _) = self.ends(selected, shown)?;
                Some((from, shown.iter().position(|r| r == row)?))
            })
            .flatten();
        if let Some(range) = range {
            return self.range(selected, shown, range, mods.command);
        }
        match selected.iter().position(|r| r == row) {
            Some(i) if mods.command => drop(selected.remove(i)),
            None if mods.command => selected.push(row.clone()),
            _ => *selected = vec![row.clone()],
        }
        self.ends = Some((row.clone(), row.clone()));
        self.left.clone_from(selected);
    }

    /// Down or Up, with Shift (`add`) or alone; the row to be seen.
    pub(crate) fn step(
        &mut self,
        selected: &mut Vec<T>,
        shown: &[T],
        down: bool,
        add: bool,
    ) -> Option<T> {
        let last = shown.len().checked_sub(1)?;
        let ends = self.ends(selected, shown);
        let to = match (ends, down) {
            (Some((_, at)), true) => (at + 1).min(last),
            (Some((_, at)), false) => at.saturating_sub(1),
            (None, true) => 0,
            (None, false) => last,
        };
        let from = ends.map_or(to, |(from, _)| from);
        self.range(selected, shown, (if add { from } else { to }, to), false);
        Some(shown[to].clone())
    }

    fn range(
        &mut self,
        selected: &mut Vec<T>,
        shown: &[T],
        (from, to): (usize, usize),
        besides: bool,
    ) {
        if !besides {
            selected.clear();
        }
        for row in &shown[from.min(to)..=from.max(to)] {
            if !selected.contains(row) {
                selected.push(row.clone());
            }
        }
        self.ends = Some((shown[from].clone(), shown[to].clone()));
        self.left.clone_from(selected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    const SHIFT: Modifiers = Modifiers::SHIFT;
    const COMMAND: Modifiers = Modifiers::COMMAND;

    /// The rows a list of `shown` has selected after clicks on `clicks`.
    fn after(shown: &str, clicks: &[(char, Modifiers)]) -> String {
        let shown: Vec<char> = shown.chars().collect();
        let (mut picks, mut selected) = (Picks::default(), Vec::new());
        for (row, mods) in clicks {
            picks.click(&mut selected, &shown, row, *mods);
        }
        selected.sort_by_key(|r| shown.iter().position(|s| s == r));
        selected.into_iter().collect()
    }

    #[test]
    fn shift_selects_all_between() {
        let none = Modifiers::NONE;
        let both = SHIFT | COMMAND;
        for (clicks, selected) in [
            (vec![('b', none), ('e', SHIFT)], "bcde"),
            // Upwards, and the other way from the same row.
            (vec![('d', none), ('b', SHIFT)], "bcd"),
            (vec![('d', none), ('b', SHIFT), ('f', SHIFT)], "def"),
            // One in, one out.
            (vec![('a', none), ('c', COMMAND), ('e', COMMAND)], "ace"),
            (vec![('a', none), ('c', COMMAND), ('a', COMMAND)], "c"),
            // From the one that came in last.
            (vec![('a', none), ('c', COMMAND), ('e', SHIFT)], "cde"),
            // Another range besides.
            (
                vec![('a', none), ('b', SHIFT), ('d', COMMAND), ('f', both)],
                "abdef",
            ),
            // Nothing was selected: only this one.
            (vec![('c', SHIFT)], "c"),
        ] {
            assert_eq!(after("abcdef", &clicks), selected, "{clicks:?}");
        }
        // As they are seen: another order, some left out.
        assert_eq!(after("feba", &[('e', none), ('a', SHIFT)]), "eba");
    }

    /// What was clicked is not seen any more, or somebody else has selected since: from the
    /// first that is seen and selected.
    #[test]
    fn a_range_begins_at_what_is_selected_and_seen() {
        let (mut picks, mut selected) = (Picks::default(), vec!['c', 'd']);
        let shown: Vec<char> = ('a'..='g').collect();
        picks.click(&mut selected, &shown, &'a', Modifiers::NONE);
        selected = vec!['c', 'd'];
        picks.click(&mut selected, &shown, &'f', SHIFT);
        assert_eq!(selected, ['c', 'd', 'e', 'f']);
        // 'c' is in a folder that was closed.
        picks.click(&mut selected, &['a', 'b', 'e', 'f', 'g'], &'g', SHIFT);
        assert_eq!(selected, ['e', 'f', 'g']);
    }

    #[test]
    fn shift_and_the_arrows_make_it_longer_and_shorter() {
        let shown: Vec<char> = ('a'..='e').collect();
        let (mut picks, mut selected) = (Picks::default(), Vec::new());
        picks.click(&mut selected, &shown, &'c', Modifiers::NONE);
        for (down, add, expected) in [
            (true, true, "cd"),
            (true, true, "cde"),
            (true, true, "cde"),
            (false, true, "cd"),
            (false, true, "c"),
            (false, true, "bc"),
            (false, false, "a"),
            (true, false, "b"),
        ] {
            let seen = picks.step(&mut selected, &shown, down, add).unwrap();
            assert!(selected.contains(&seen));
            assert_eq!(selected.iter().collect::<String>(), expected);
        }
        let (mut none, mut nothing) = (Picks::default(), Vec::new());
        assert_eq!(none.step(&mut nothing, &shown, false, false), Some('e'));
        assert_eq!(none.step(&mut Vec::new(), &[], true, false), None);
    }
}
