use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use ts_rs::TS;
use uuid::Uuid;

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl TS for $name {
            type WithoutGenerics = Self;
            fn decl() -> String {
                <String as TS>::decl()
            }
            fn decl_concrete() -> String {
                <String as TS>::decl_concrete()
            }
            fn name() -> String {
                <String as TS>::name()
            }
            fn inline() -> String {
                <String as TS>::inline()
            }
            fn inline_flattened() -> String {
                <String as TS>::inline_flattened()
            }
        }

        impl $name {
            /// Generates a new time-ordered RFC 9562 UUIDv7 identifier.
            pub fn new_v7() -> Self {
                Self(Uuid::now_v7())
            }

            /// Wraps an existing UUID.
            pub const fn from_uuid(uuid: Uuid) -> Self {
                Self(uuid)
            }

            /// Returns the inner UUID.
            pub const fn as_uuid(&self) -> Uuid {
                self.0
            }

            /// Returns the canonical lowercase hyphenated UUID string.
            pub fn as_canonical_string(&self) -> String {
                self.0.hyphenated().to_string()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0.hyphenated())
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Ok(Self(Uuid::parse_str(s)?))
            }
        }

        impl From<Uuid> for $name {
            fn from(value: Uuid) -> Self {
                Self(value)
            }
        }

        impl From<$name> for Uuid {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

define_id!(
    /// Permanent UUIDv7 identifier for a Project.
    ProjectId
);
define_id!(
    /// Permanent UUIDv7 identifier for a Collection.
    CollectionId
);
define_id!(
    /// Permanent UUIDv7 identifier for a Request.
    RequestId
);
define_id!(
    /// Permanent UUIDv7 identifier for a stored HTTP Response.
    ResponseId
);
define_id!(
    /// Permanent UUIDv7 identifier for a SQLite chunked binary BLOB.
    BlobId
);
define_id!(
    /// Permanent UUIDv7 identifier for a local ApiOTeam client installation.
    ClientId
);
define_id!(
    /// Permanent UUIDv7 identifier for a portable JSON repository.
    RepositoryId
);
define_id!(
    /// Permanent UUIDv7 identifier for a synchronization lock lease.
    LockId
);
define_id!(
    /// Permanent UUIDv7 identifier for a preserved synchronization conflict.
    ConflictId
);
define_id!(
    /// Permanent UUIDv7 identifier for a configured storage provider.
    ProviderId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuidv7_ids_are_version_7_and_parse_roundtrip() {
        let a = ProjectId::new_v7();
        let b = ProjectId::new_v7();
        assert_eq!(a.as_uuid().get_version_num(), 7);
        assert_eq!(b.as_uuid().get_version_num(), 7);
        assert_ne!(a, b);
        assert!(b >= a, "UUIDv7 must be monotonically ordered");

        let s = a.to_string();
        assert_eq!(s.len(), 36);
        let parsed = ProjectId::from_str(&s).expect("valid UUIDv7 string");
        assert_eq!(parsed, a);
    }
}
