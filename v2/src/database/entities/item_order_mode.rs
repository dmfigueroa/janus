use sea_orm::{ActiveEnum, DeriveActiveEnum, EnumIter};

#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "Text")]
pub enum ItemOrderMode {
    #[sea_orm(string_value = "release")]
    Release,
    #[sea_orm(string_value = "custom")]
    Custom,
}

impl ItemOrderMode {
    pub fn parse(value: &str) -> Option<Self> {
        Self::try_from_value(&value.to_owned()).ok()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::Custom => "custom",
        }
    }
}
