use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, DeserializeOwned},
};
use std::{borrow::Cow, fmt};

const INTERNAL_ERROR_MESSAGE: &str =
    "The operation failed unexpectedly. Verify its state before retrying.";

#[derive(Clone, Copy, Serialize)]
#[serde(untagged)]
pub(super) enum JsonNumber {
    Integer(i64),
    Float(f64),
}

impl JsonNumber {
    const fn as_i64(self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(value),
            Self::Float(_) => None,
        }
    }
}

impl<'de> Deserialize<'de> for JsonNumber {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct JsonNumberVisitor;

        impl de::Visitor<'_> for JsonNumberVisitor {
            type Value = JsonNumber;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON number")
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(JsonNumber::Integer(value))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(i64::try_from(value)
                    .map_or(JsonNumber::Float(value as f64), JsonNumber::Integer))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
                if !value.is_finite() {
                    return Err(E::custom("expected finite number"));
                }
                if value.fract() == 0.0 && value >= i64::MIN as f64 && value < i64::MAX as f64 {
                    Ok(JsonNumber::Integer(value as i64))
                } else {
                    Ok(JsonNumber::Float(value))
                }
            }
        }

        deserializer.deserialize_any(JsonNumberVisitor)
    }
}

fn deserialize_lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Lenient<T> {
        Valid(T),
        Ignored(de::IgnoredAny),
    }

    Ok(match Lenient::<T>::deserialize(deserializer)? {
        Lenient::Valid(value) => Some(value),
        Lenient::Ignored(_) => None,
    })
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum BatchInput<T> {
    Null(()),
    Entry(T),
    Other(de::IgnoredAny),
}

impl<T: Default> BatchInput<T> {
    /// Returns `None` for JSON `null` (which v1 turns into `internal_error`).
    pub(super) fn into_entry(self) -> Option<T> {
        match self {
            Self::Null(()) => None,
            Self::Entry(entry) => Some(entry),
            Self::Other(_) => Some(T::default()),
        }
    }
}

fn deserialize_non_empty<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let items = Vec::<T>::deserialize(deserializer)?;
    if items.is_empty() {
        return Err(de::Error::custom("removals must be a non-empty array."));
    }
    Ok(items)
}

#[derive(Deserialize)]
#[serde(bound(deserialize = ""))]
pub(super) struct RemovalsArgs<Command: RemovalCommand> {
    #[serde(deserialize_with = "deserialize_non_empty")]
    pub(super) removals: Vec<BatchInput<Command::Input>>,
}

pub(super) trait RemovalCommand:
    Sized + TryFrom<Self::Input, Error = RemovalOutcome>
{
    type Input: Default + DeserializeOwned;
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct ItemRemovalInput {
    #[serde(deserialize_with = "deserialize_lenient")]
    watchlist_id: Option<JsonNumber>,
    #[serde(deserialize_with = "deserialize_lenient")]
    watchlist_item_id: Option<JsonNumber>,
}

pub(super) struct ItemRemoval {
    pub(super) watchlist_id: i64,
    pub(super) item_id: i64,
}

impl RemovalCommand for ItemRemoval {
    type Input = ItemRemovalInput;
}

impl TryFrom<ItemRemovalInput> for ItemRemoval {
    type Error = RemovalOutcome;

    fn try_from(input: ItemRemovalInput) -> Result<Self, Self::Error> {
        match (
            input.watchlist_id.and_then(JsonNumber::as_i64),
            input.watchlist_item_id.and_then(JsonNumber::as_i64),
        ) {
            (Some(watchlist_id), Some(item_id)) => Ok(Self {
                watchlist_id,
                item_id,
            }),
            _ => Err(RemovalOutcome::validation_error(
                input.watchlist_id,
                EchoedTarget::Item {
                    watchlist_item_id: input.watchlist_item_id,
                },
                "watchlistId and watchlistItemId are required.",
            )),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct ParentRemovalInput {
    #[serde(deserialize_with = "deserialize_lenient")]
    watchlist_id: Option<JsonNumber>,
    #[serde(deserialize_with = "deserialize_lenient")]
    parent_id: Option<String>,
}

pub(super) struct ParentRemoval {
    pub(super) watchlist_id: i64,
    pub(super) parent_id: String,
}

impl RemovalCommand for ParentRemoval {
    type Input = ParentRemovalInput;
}

impl TryFrom<ParentRemovalInput> for ParentRemoval {
    type Error = RemovalOutcome;

    fn try_from(input: ParentRemovalInput) -> Result<Self, Self::Error> {
        match (
            input.watchlist_id.and_then(JsonNumber::as_i64),
            input.parent_id,
        ) {
            (Some(watchlist_id), Some(parent_id)) => Ok(Self {
                watchlist_id,
                parent_id,
            }),
            (_, parent_id) => Err(RemovalOutcome::validation_error(
                input.watchlist_id,
                EchoedTarget::Parent { parent_id },
                "watchlistId and parentId are required.",
            )),
        }
    }
}

#[derive(Serialize)]
pub(super) struct BatchEnvelope {
    pub(super) results: Vec<BatchResult>,
}

#[derive(Serialize)]
pub(super) struct BatchResult {
    pub(super) index: usize,
    #[serde(flatten)]
    pub(super) outcome: RemovalOutcome,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum ConfirmedTarget {
    #[serde(rename_all = "camelCase")]
    Item { watchlist_item_id: i64 },
    #[serde(rename_all = "camelCase")]
    Parent { parent_id: String },
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum EchoedTarget {
    #[serde(rename_all = "camelCase")]
    Item {
        #[serde(skip_serializing_if = "Option::is_none")]
        watchlist_item_id: Option<JsonNumber>,
    },
    #[serde(rename_all = "camelCase")]
    Parent {
        #[serde(skip_serializing_if = "Option::is_none")]
        parent_id: Option<String>,
    },
}

#[derive(Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub(super) enum RemovalOutcome {
    #[serde(rename_all = "camelCase")]
    Removed {
        success: bool,
        message: Cow<'static, str>,
        watchlist_id: i64,
        #[serde(flatten)]
        target: ConfirmedTarget,
        affected_count: u64,
    },
    #[serde(rename_all = "camelCase")]
    ValidationError {
        success: bool,
        message: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        watchlist_id: Option<JsonNumber>,
        #[serde(flatten)]
        target: EchoedTarget,
        affected_count: u64,
    },
    InternalError {
        success: bool,
        message: &'static str,
    },
}

impl RemovalOutcome {
    pub(super) const fn removed(
        watchlist_id: i64,
        target: ConfirmedTarget,
        affected_count: u64,
        message: Cow<'static, str>,
    ) -> Self {
        Self::Removed {
            success: true,
            message,
            watchlist_id,
            target,
            affected_count,
        }
    }

    const fn validation_error(
        watchlist_id: Option<JsonNumber>,
        target: EchoedTarget,
        message: &'static str,
    ) -> Self {
        Self::ValidationError {
            success: false,
            message,
            watchlist_id,
            target,
            affected_count: 0,
        }
    }

    pub(super) const fn internal_error() -> Self {
        Self::InternalError {
            success: false,
            message: INTERNAL_ERROR_MESSAGE,
        }
    }
}
