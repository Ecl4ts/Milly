//! Shards: the connections that make up a client.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::gateway::Shard;
use crate::internal::RwLock;

/// The running shards of a client. A client without sharding has one, with number 0.
#[derive(Default)]
pub(crate) struct ShardManager {
    pub(crate) shards: RwLock<BTreeMap<u16, Arc<Shard>>>,
    /// `Some` if the client was told how many shards there are.
    pub(crate) shard_count: RwLock<Option<u16>>,
    pub(crate) shard_id: RwLock<Option<u16>>,
}

impl ShardManager {
    /// The shard responsible for a guild.
    #[allow(dead_code)]
    pub(crate) fn for_guild(&self, guild_id: Option<u64>) -> Option<Arc<Shard>> {
        let shards = self.shards.read();
        let count = self.shard_count.read().unwrap_or(1).max(1);
        let id = guild_id.map_or(0, |id| ((id >> 22) % u64::from(count)) as u16);
        shards.get(&id).or_else(|| shards.values().next()).cloned()
    }
}
