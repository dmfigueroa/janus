mod custom_form;
mod detail;
mod results;

use askama::Template;
pub(super) use custom_form::CustomFormView;
pub(super) use detail::{DetailView, detail_json, detail_view};
pub(super) use results::{SearchView, search_view};

#[derive(Template)]
#[template(path = "search.html")]
pub(super) struct SearchPage<'a> {
    pub(super) view: &'a SearchView,
    pub(super) custom_form: &'a CustomFormView,
    pub(super) nav: crate::features::PrimaryNav,
}

#[derive(Template)]
#[template(path = "search-screen.html")]
pub(super) struct SearchScreen<'a> {
    pub(super) view: &'a SearchView,
    pub(super) custom_form: &'a CustomFormView,
}

#[derive(Template)]
#[template(path = "custom-item-form.html")]
pub(super) struct CustomItemFormTemplate<'a> {
    pub(super) custom_form: &'a CustomFormView,
}

#[derive(Template)]
#[template(path = "search-results.html")]
pub(super) struct SearchResults<'a> {
    pub(super) view: &'a SearchView,
}

#[derive(Template)]
#[template(path = "search-detail.html")]
pub(super) struct SearchDetail<'a> {
    pub(super) view: &'a DetailView,
}
