use std::collections::HashMap;
use std::sync::Arc;

use crate::matter::protocol::{AttributeUpdate, EndpointRef, MatterEvent, MatterNode, NodeId};

// Every node of the last `start_listening`, kept current by events. `seq`
// counts every update broadcast so far, so a snapshot taken under the lock is
// exactly "everything up to `seq`".
#[derive(Default)]
pub(super) struct NodeCache {
    seq: u64,
    // `Arc` so snapshots are cheap; a node is copied only when it changes
    // while a snapshot still holds it.
    nodes: HashMap<NodeId, Arc<MatterNode>>,
}

#[derive(Clone, Debug)]
pub struct NodeSnapshot {
    pub seq: u64,
    pub nodes: HashMap<NodeId, Arc<MatterNode>>,
}

#[derive(Clone, Debug)]
pub struct NodeUpdate {
    pub seq: u64,
    pub kind: NodeUpdateKind,
}

#[derive(Clone, Debug)]
pub enum NodeUpdateKind {
    // The whole cache was replaced after a (re)connect: rebuild from a new
    // snapshot.
    Resynced,
    Event(MatterEvent),
}

impl NodeCache {
    pub(super) fn snapshot(&self) -> NodeSnapshot {
        NodeSnapshot {
            seq: self.seq,
            nodes: self.nodes.clone(),
        }
    }

    pub(super) fn node(&self, node_id: NodeId) -> Option<Arc<MatterNode>> {
        self.nodes.get(&node_id).cloned()
    }

    pub(super) fn replace(&mut self, nodes: Vec<MatterNode>) -> NodeUpdate {
        self.nodes = nodes
            .into_iter()
            .map(|node| (node.node_id, Arc::new(node)))
            .collect();
        self.next(NodeUpdateKind::Resynced)
    }

    pub(super) fn apply(&mut self, event: MatterEvent) -> NodeUpdate {
        match &event {
            MatterEvent::NodeAdded(node) | MatterEvent::NodeUpdated(node) => {
                self.nodes.insert(node.node_id, Arc::new(node.clone()));
            }
            MatterEvent::NodeRemoved(node_id) => {
                self.nodes.remove(node_id);
            }
            MatterEvent::AttributeUpdated(AttributeUpdate {
                node_id,
                path,
                value,
            }) => {
                // `null` is stored, not removed: it is also the value of a
                // nullable attribute (e.g. OnOff `StartUpOnOff`).
                if let Some(node) = self.nodes.get_mut(node_id) {
                    Arc::make_mut(node).attributes.insert(*path, value.clone());
                }
            }
            MatterEvent::EndpointRemoved(EndpointRef {
                node_id,
                endpoint_id,
            }) => {
                if let Some(node) = self.nodes.get_mut(node_id) {
                    Arc::make_mut(node)
                        .attributes
                        .retain(|path, _| path.endpoint_id != *endpoint_id);
                }
            }
            // The new endpoint's attributes arrive with `node_updated` or
            // `attribute_updated`.
            MatterEvent::EndpointAdded(_)
            | MatterEvent::NodeEvent(_)
            | MatterEvent::ServerInfoUpdated(_)
            | MatterEvent::ServerShutdown(_) => {}
        }
        self.next(NodeUpdateKind::Event(event))
    }

    fn next(&mut self, kind: NodeUpdateKind) -> NodeUpdate {
        self.seq += 1;
        NodeUpdate {
            seq: self.seq,
            kind,
        }
    }
}
