use serde::Serialize;

#[derive(Serialize)]
pub(super) struct BatchEnvelope<T> {
    pub(super) results: Vec<IndexedResult<T>>,
}

#[derive(Serialize)]
pub(super) struct IndexedResult<T> {
    pub(super) index: usize,
    #[serde(flatten)]
    pub(super) outcome: T,
}
