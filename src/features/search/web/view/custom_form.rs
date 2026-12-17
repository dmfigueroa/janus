use crate::features::search::SearchableMediaType;
use crate::features::search::destination::{ListChoice, anticipated_choice};
use crate::features::watchlists::addition::new_custom_id;

pub(in crate::features::search::web) struct CustomFormView {
    pub(in crate::features::search::web) provider_id: String,
    pub(in crate::features::search::web) title: String,
    pub(in crate::features::search::web) media_type: String,
    pub(in crate::features::search::web) year: String,
    pub(in crate::features::search::web) overview: String,
    pub(in crate::features::search::web) title_error: String,
    pub(in crate::features::search::web) year_error: String,
    pub(in crate::features::search::web) form_error: String,
    pub(in crate::features::search::web) watchlists: Vec<ListChoice>,
    pub(in crate::features::search::web) selected_id: Option<i64>,
    pub(in crate::features::search::web) anticipated_id: Option<i64>,
    pub(in crate::features::search::web) selected_name: String,
    pub(in crate::features::search::web) insertion_position: String,
    pub(in crate::features::search::web) has_lists: bool,
    pub(in crate::features::search::web) has_multiple_lists: bool,
}

impl CustomFormView {
    pub(in crate::features::search::web) fn for_context(
        query: &str,
        media_type: SearchableMediaType,
        watchlists: Vec<ListChoice>,
        preferred_watchlist: Option<i64>,
    ) -> Self {
        let anticipated = anticipated_choice(&watchlists, preferred_watchlist);
        let selected_id = anticipated.map(|list| list.id);
        let selected_name = anticipated
            .map(|list| list.name.clone())
            .unwrap_or_default();
        let has_lists = !watchlists.is_empty();
        let has_multiple_lists = watchlists.len() > 1;
        Self {
            provider_id: new_custom_id(),
            title: query.trim().to_owned(),
            media_type: default_custom_media_type(media_type).to_owned(),
            year: String::new(),
            overview: String::new(),
            title_error: String::new(),
            year_error: String::new(),
            form_error: String::new(),
            watchlists,
            selected_id,
            anticipated_id: selected_id,
            selected_name,
            insertion_position: "end".to_owned(),
            has_lists,
            has_multiple_lists,
        }
    }

    pub(in crate::features::search::web) fn with_destinations(
        mut self,
        watchlists: Vec<ListChoice>,
        selected_id: Option<i64>,
        insertion_position: &str,
    ) -> Self {
        let anticipated = anticipated_choice(&watchlists, selected_id);
        let resolved_id = anticipated.map(|list| list.id);
        let selected_name = anticipated
            .map(|list| list.name.clone())
            .unwrap_or_default();
        self.has_lists = !watchlists.is_empty();
        self.has_multiple_lists = watchlists.len() > 1;
        self.selected_id = resolved_id;
        self.anticipated_id = resolved_id;
        self.selected_name = selected_name;
        self.insertion_position = if insertion_position == "beginning" {
            "beginning".to_owned()
        } else {
            "end".to_owned()
        };
        self.watchlists = watchlists;
        self
    }

    pub(in crate::features::search::web) fn beginning_selected(&self) -> bool {
        self.insertion_position == "beginning"
    }

    pub(in crate::features::search::web) fn with_errors(
        mut self,
        title_error: &str,
        year_error: &str,
        form_error: &str,
    ) -> Self {
        self.title_error = title_error.to_owned();
        self.year_error = year_error.to_owned();
        self.form_error = form_error.to_owned();
        self
    }
}

fn default_custom_media_type(media_type: SearchableMediaType) -> &'static str {
    match media_type {
        SearchableMediaType::Book => "book",
        SearchableMediaType::Game => "game",
        SearchableMediaType::Comic => "comic",
        SearchableMediaType::Movie
        | SearchableMediaType::Tv
        | SearchableMediaType::Anime
        | SearchableMediaType::Manga => "movie",
    }
}

impl Default for CustomFormView {
    fn default() -> Self {
        Self {
            provider_id: String::new(),
            title: String::new(),
            media_type: "movie".to_owned(),
            year: String::new(),
            overview: String::new(),
            title_error: String::new(),
            year_error: String::new(),
            form_error: String::new(),
            watchlists: Vec::new(),
            selected_id: None,
            anticipated_id: None,
            selected_name: String::new(),
            insertion_position: "end".to_owned(),
            has_lists: false,
            has_multiple_lists: false,
        }
    }
}
