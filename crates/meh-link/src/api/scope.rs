use crate::pairing::DeviceKind;
use serde::{Deserialize, Serialize};

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Scope {
    Read,
    Operate,
    Manage,
    Admin,
    Work,
    App,
    Install,
    Member,
    Ticket,
    Anyone,
}

impl Scope {
    pub const ALL: &[Self] = <Self as strum::VariantArray>::VARIANTS;

    pub fn name(self) -> &'static str {
        self.into()
    }

    pub const fn is_for_a_device(self) -> bool {
        !matches!(self, Self::Ticket | Self::Anyone)
    }
}

impl DeviceKind {
    pub fn scopes(self) -> &'static [Scope] {
        use Scope::{Admin, App, Install, Manage, Member, Operate, Read, Work};
        match self {
            Self::App => &[Read, Operate, Manage, Admin, App, Install, Member],
            Self::Script => &[Read, Operate, Manage, Admin, Member],
            Self::Phone => &[Read, Operate, Manage, Member],
            Self::Computer => &[Work, Member],
            Self::Unknown => &[],
        }
    }
}
