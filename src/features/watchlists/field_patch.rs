use serde::{Deserialize, Deserializer};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FieldPatch<T> {
    #[default]
    Keep,
    Clear,
    Replace(T),
}

impl<T> FieldPatch<T> {
    pub fn try_map<U, E>(self, parse: impl FnOnce(T) -> Result<U, E>) -> Result<FieldPatch<U>, E> {
        match self {
            Self::Keep => Ok(FieldPatch::Keep),
            Self::Clear => Ok(FieldPatch::Clear),
            Self::Replace(value) => parse(value).map(FieldPatch::Replace),
        }
    }

    pub(super) fn into_sql_value(
        self,
        map: impl FnOnce(T) -> Option<String>,
    ) -> Option<sea_orm::Value> {
        match self {
            Self::Keep => None,
            Self::Clear => Some(Option::<String>::None.into()),
            Self::Replace(value) => Some(map(value).into()),
        }
    }

    pub fn as_ref(&self) -> FieldPatch<&T> {
        match self {
            Self::Keep => FieldPatch::Keep,
            Self::Clear => FieldPatch::Clear,
            Self::Replace(value) => FieldPatch::Replace(value),
        }
    }

    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Replace(value) => Some(value),
            Self::Keep | Self::Clear => None,
        }
    }

    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for FieldPatch<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<T>::deserialize(deserializer).map(|value| value.map_or(Self::Clear, Self::Replace))
    }
}
