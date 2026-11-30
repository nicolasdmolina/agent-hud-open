//! Whether a HUD page still has a graphics process (Agent HUD Fork, ticket
//! 88). A page's script runs in its own process and its picture is painted
//! in the app's graphics process. When that one hangs, WebKit gives it up
//! after 15 s and starts no other, as the page's connection to it never
//! closes: the page answers, holds its scene and draws nothing, for good. A
//! graphics process that ends is replaced within a second, so a page that
//! had one and has had none for several looks in a row is lost.

/// A shown HUD whose page had a graphics process and has had none this many
/// looks in a row is lost.
const LIMIT: u8 = 4;

#[derive(Default)]
pub(super) struct Graphics {
    /// This page has had a graphics process.
    had: bool,
    /// Looks in a row at which a shown HUD's page, having had one, had none.
    missing: u8,
}

impl Graphics {
    /// A look at whether the page's view names a graphics process: true once
    /// a shown HUD's page that had one has had none `LIMIT` looks in a row.
    /// A page that never had one, a hidden HUD or a page already lost is not
    /// judged.
    pub(super) fn look(&mut self, present: bool, shown: bool, lost: bool) -> bool {
        self.had |= present && !lost;
        if present || !shown || lost || !self.had {
            self.missing = 0;
            return false;
        }
        self.missing += 1;
        self.missing >= LIMIT
    }

    /// The page is lost: the one loaded next starts with no graphics process.
    pub(super) fn start_over(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shown_page_that_lost_its_graphics_process_is_lost_after_some_looks() {
        let mut graphics = Graphics::default();
        // A page that never had one is not judged: it is starting.
        for _ in 0..2 * LIMIT {
            assert!(!graphics.look(false, true, false));
        }
        assert!(!graphics.look(true, true, false));
        for _ in 1..LIMIT {
            assert!(!graphics.look(false, true, false));
        }
        assert!(graphics.look(false, true, false));
        // A new graphics process, a hidden HUD or a lost page starts the count over.
        for reset in [
            (true, true, false),
            (false, false, false),
            (false, true, true),
        ] {
            assert!(!graphics.look(reset.0, reset.1, reset.2));
            assert!(!graphics.look(false, true, false));
        }
    }

    #[test]
    fn the_page_loaded_after_a_loss_is_not_judged_until_it_has_a_graphics_process() {
        let mut graphics = Graphics::default();
        assert!(!graphics.look(true, true, false));
        graphics.start_over();
        // The new page's graphics process while its HUD is still lost does not count.
        assert!(!graphics.look(true, true, true));
        for _ in 0..2 * LIMIT {
            assert!(!graphics.look(false, true, false));
        }
    }
}
