//! Finds the view that an interaction belongs to.

use std::collections::HashMap;
use std::sync::Arc;

use super::dynamic::Dynamic;
use super::item::Item;
use super::view::{AnyView, Kind};
use crate::Interaction;
use crate::components::Component;
use crate::enums::ComponentType;
use crate::internal::Mutex;

/// The type and custom ID of a component.
type Key = (i32, String);

#[derive(Default)]
struct Tables {
    /// By message. `None` is for persistent views that were added without one.
    views: HashMap<Option<u64>, HashMap<Key, (Item, AnyView)>>,
    /// Views whose items follow changes to their message.
    synced: HashMap<u64, AnyView>,
    /// Types of dynamic items: those registered with the client, and those in active views.
    dynamic: Vec<Arc<Dynamic>>,
    view_dynamic: Vec<(AnyView, Arc<Dynamic>)>,
    /// By custom ID.
    modals: HashMap<String, AnyView>,
}

/// The views that are waiting for interactions.
#[derive(Default)]
pub(crate) struct ViewStore(Mutex<Tables>);

impl ViewStore {
    pub(crate) fn add_view(&self, view: &AnyView, message_id: Option<u64>) {
        let mut tables = self.0.lock();
        if let Kind::Modal(parts) = &view.0.core().kind {
            tables.modals.insert(parts.lock().custom_id.clone(), view.clone());
            return;
        }
        let (mut dynamic, mut items) = (Vec::new(), Vec::new());
        for item in view.walk_children().into_iter().filter(Item::is_dispatchable) {
            let kind = item.0.common().dynamic.read().clone();
            match kind {
                Some(kind) => dynamic.push((view.clone(), kind)),
                None => items.push(item),
            }
        }
        let items: HashMap<_, _> = items
            .into_iter()
            .filter_map(|item| Some(((item.type_().value(), item.custom_id()?), (item, view.clone()))))
            .collect();
        // The view may have been stored before with other items, or for another message.
        Self::remove(&mut tables, view);
        *view.0.core().cache_key.lock() = message_id;
        tables.view_dynamic.extend(dynamic);
        if items.is_empty() {
            return;
        }
        tables.views.entry(message_id).or_default().extend(items);
        if let Some(message_id) = message_id {
            tables.synced.insert(message_id, view.clone());
        }
    }

    fn remove(tables: &mut Tables, view: &AnyView) {
        if let Kind::Modal(parts) = &view.0.core().kind {
            let custom_id = &parts.lock().custom_id;
            if tables.modals.get(custom_id) == Some(view) {
                tables.modals.remove(custom_id);
            }
            return;
        }
        tables.view_dynamic.retain(|(other, _)| other != view);
        let key = *view.0.core().cache_key.lock();
        if let Some(items) = tables.views.get_mut(&key) {
            items.retain(|_, (_, other)| other != view);
            if items.is_empty() {
                tables.views.remove(&key);
            }
        }
        if let Some(message_id) = key
            && tables.synced.get(&message_id) == Some(view)
        {
            tables.synced.remove(&message_id);
        }
    }

    pub(crate) fn remove_view(&self, view: &AnyView) {
        Self::remove(&mut self.0.lock(), view);
    }

    pub(crate) fn persistent_views(&self) -> Vec<AnyView> {
        let tables = self.0.lock();
        let mut out: Vec<AnyView> = Vec::new();
        for (_, view) in tables.views.values().flat_map(HashMap::values) {
            if view.is_persistent() && !out.contains(view) {
                out.push(view.clone());
            }
        }
        out
    }

    pub(crate) fn add_dynamic(&self, kind: Arc<Dynamic>) {
        let dynamic = &mut self.0.lock().dynamic;
        if !dynamic.iter().any(|known| Arc::ptr_eq(known, &kind)) {
            dynamic.push(kind);
        }
    }

    pub(crate) fn remove_dynamic(&self, kind: &Arc<Dynamic>) {
        self.0.lock().dynamic.retain(|known| !Arc::ptr_eq(known, kind));
    }

    /// Updates the view of a message that was edited.
    pub(crate) fn update_from_message(&self, message_id: u64, components: &[Component]) {
        let view = self.0.lock().synced.get(&message_id).cloned();
        if let Some(view) = view {
            view.refresh(components);
        }
    }

    pub(crate) fn remove_message_tracking(&self, message_id: u64) -> Option<AnyView> {
        self.0.lock().synced.remove(&message_id)
    }

    /// Hands a submitted modal to its view, in a task of its own.
    pub(crate) fn dispatch_modal(&self, custom_id: &str, interaction: &Interaction) {
        let Some(modal) = self.0.lock().modals.get(custom_id).cloned() else {
            log::debug!("Modal interaction referencing unknown custom_id {custom_id}. Discarding");
            return;
        };
        tokio::spawn(modal.0.submit(interaction.clone()));
    }

    /// Hands a component interaction to its view, in a task of its own.
    pub(crate) fn dispatch(&self, kind: ComponentType, custom_id: &str, interaction: &Interaction) {
        let key = (kind.value(), custom_id.to_owned());
        let message_id = interaction.message.as_ref().map(|message| message.id);
        let (dynamic, found) = {
            let tables = self.0.lock();
            let mut dynamic = tables.dynamic.clone();
            for (_, kind) in &tables.view_dynamic {
                if !dynamic.iter().any(|known| Arc::ptr_eq(known, kind)) {
                    dynamic.push(kind.clone());
                }
            }
            let by_message = message_id.and_then(|id| tables.views.get(&Some(id))?.get(&key));
            (dynamic, by_message.or_else(|| tables.views.get(&None)?.get(&key)).cloned())
        };
        for kind in dynamic {
            kind.dispatch(custom_id, interaction);
        }
        if let Some((item, view)) = found {
            tokio::spawn(view.0.dispatch(item, interaction.clone()));
        }
    }
}
