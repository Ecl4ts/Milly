//! Views.

use std::sync::Arc;

use serde_json::Value;

use crate::state::State;

/// What messages need to know about a view, whatever its type.
pub(crate) trait ErasedView: Send + Sync {
    /// The `components` of the message payload.
    fn to_components(&self) -> Vec<Value>;
    /// Whether the message needs the `components_v2` flag.
    fn has_components_v2(&self) -> bool;
    /// Called once the view is part of a message, so that it can receive interactions.
    fn attached(self: Arc<Self>, state: &State, message_id: Option<u64>);
}

/// A view of any type. Cloning it is cheap, and clones are the same view.
#[derive(Clone)]
pub struct AnyView(pub(crate) Arc<dyn ErasedView>);

impl std::fmt::Debug for AnyView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnyView").finish_non_exhaustive()
    }
}

/// Things that can be passed as the `view` of a message. `None` removes the view when editing.
pub trait IntoView {
    /// Gets the view.
    fn into_view(self) -> Option<AnyView>;
}
impl IntoView for AnyView {
    fn into_view(self) -> Option<AnyView> {
        Some(self)
    }
}
impl IntoView for Option<AnyView> {
    fn into_view(self) -> Option<AnyView> {
        self
    }
}
