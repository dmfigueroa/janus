pub mod lineups;
pub mod search;
pub mod watchlists;

pub mod smoke {
    use askama::Template;
    use axum::{http::StatusCode, response::Response};

    #[derive(Template)]
    #[template(path = "smoke.html")]
    struct SmokePage;

    pub async fn page() -> Response {
        crate::http::render_template(StatusCode::OK, &SmokePage, "Unable to render page")
    }
}

/// `aria-current` values for the shared bottom navigation.
#[derive(Clone, Copy)]
pub struct PrimaryNav {
    pub watch: &'static str,
    pub lists: &'static str,
    pub search: &'static str,
}

impl PrimaryNav {
    const NONE: Self = Self {
        watch: "false",
        lists: "false",
        search: "false",
    };
    pub fn watch() -> Self {
        Self {
            watch: "page",
            ..Self::NONE
        }
    }
    pub fn lists() -> Self {
        Self {
            lists: "page",
            ..Self::NONE
        }
    }
    pub fn search() -> Self {
        Self {
            search: "page",
            ..Self::NONE
        }
    }
    pub fn none() -> Self {
        Self::NONE
    }
}
