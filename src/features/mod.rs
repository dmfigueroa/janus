pub mod smoke;

pub mod lineups;
pub mod search;
pub mod watchlists;

/// `aria-current` values for the shared bottom navigation.
#[derive(Clone, Copy)]
pub struct PrimaryNav {
    pub watch: &'static str,
    pub lists: &'static str,
    pub search: &'static str,
}

impl PrimaryNav {
    pub fn watch() -> Self {
        Self {
            watch: "page",
            lists: "false",
            search: "false",
        }
    }

    pub fn lists() -> Self {
        Self {
            watch: "false",
            lists: "page",
            search: "false",
        }
    }

    pub fn search() -> Self {
        Self {
            watch: "false",
            lists: "false",
            search: "page",
        }
    }

    pub fn none() -> Self {
        Self {
            watch: "false",
            lists: "false",
            search: "false",
        }
    }
}
