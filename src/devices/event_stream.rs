use std::sync::Arc;

use async_stream::stream;
use futures::Stream;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use crate::devices::Devices;
use crate::models::device_event::{DeviceEvent, DeviceSnapshot, DeviceUpdate};

// A snapshot, then every update. A client that falls behind gets a fresh
// snapshot instead of being disconnected; updates the snapshot already
// includes are skipped.
pub fn device_events(
    devices: Devices,
    first: (DeviceSnapshot, broadcast::Receiver<Arc<DeviceUpdate>>),
) -> impl Stream<Item = DeviceEvent> {
    stream! {
        let mut next = Some(first);
        while let Some((snapshot, mut updates)) = next.take() {
            let mut seq = snapshot.seq;
            yield DeviceEvent::Snapshot(snapshot);
            loop {
                match updates.recv().await {
                    Ok(update) if update.seq <= seq => {}
                    Ok(update) => {
                        seq = update.seq;
                        yield DeviceEvent::Update(update);
                    }
                    // Start over from a fresh snapshot. If the hub has
                    // stopped, the stream ends; the client's reconnect then
                    // gets a 503.
                    Err(RecvError::Lagged(_)) => {
                        next = devices.watch().ok();
                        break;
                    }
                    // The hub stopped.
                    Err(RecvError::Closed) => break,
                }
            }
        }
    }
}
