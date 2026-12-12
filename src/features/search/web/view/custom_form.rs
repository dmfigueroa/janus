pub(in crate::features::search::web) struct CustomFormView {
    pub(in crate::features::search::web) title: String,
    pub(in crate::features::search::web) media_type: String,
    pub(in crate::features::search::web) year: String,
    pub(in crate::features::search::web) overview: String,
    pub(in crate::features::search::web) title_error: String,
    pub(in crate::features::search::web) year_error: String,
    pub(in crate::features::search::web) form_error: String,
}

impl Default for CustomFormView {
    fn default() -> Self {
        Self {
            title: String::new(),
            media_type: "movie".to_owned(),
            year: String::new(),
            overview: String::new(),
            title_error: String::new(),
            year_error: String::new(),
            form_error: String::new(),
        }
    }
}
