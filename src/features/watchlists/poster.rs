use crate::images::{ThumbSize, display_url};

pub(super) fn poster_url(path: &str, size: ThumbSize) -> String {
    display_url(path, size)
}
