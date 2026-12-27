//! [`Object`], a stand-in for anything with an ID.

/// A generic Discord object: just an ID, for when creating the real model would cost a request.
///
/// ```
/// use discord::{Object, abc::Snowflake};
/// let role = Object::new(80351110224678912);
/// assert_eq!(role.created_at().to_rfc3339(), "2015-08-10T17:26:37.529+00:00");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Object {
    /// The ID of the object.
    pub id: u64,
}

impl Object {
    /// Wraps an ID.
    pub const fn new(id: u64) -> Self {
        Self { id }
    }
}

impl From<u64> for Object {
    fn from(id: u64) -> Self {
        Self { id }
    }
}

impl crate::abc::Snowflake for Object {
    fn id(&self) -> u64 {
        self.id
    }
}

impl crate::utils::IntoNullable<u64> for Object {
    fn into_nullable(self) -> Option<u64> {
        Some(self.id)
    }
}
