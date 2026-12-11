use sea_orm::FromJsonQueryResult;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, FromJsonQueryResult)]
#[serde(transparent)]
pub struct Authors(pub Vec<String>);

impl From<Vec<String>> for Authors {
    fn from(authors: Vec<String>) -> Self {
        Self(authors)
    }
}

impl std::ops::Deref for Authors {
    type Target = [String];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
