//! GET /api/events — Server-Sent Events stream of live RuntimeEvent JSON.
//!
//! Subscribes to `AppState::event_tx` broadcast channel and streams each
//! event as an SSE message. If no event_tx is configured, the stream
//! immediately closes with a comment noting the daemon is not connected.

use crate::AppState;
use axum::{
    extract::State,
    response::sse::{Event, KeepAlive, Sse},
};
use futures::stream::{self, Stream, StreamExt};
use std::{convert::Infallible, pin::Pin};

type SseStream = Pin<Box<dyn Stream<Item = Result<Event, Infallible>> + Send>>;

pub async fn sse_events(State(s): State<AppState>) -> Sse<SseStream> {
    let st: SseStream = match s.event_tx {
        None => Box::pin(stream::once(async {
            Ok::<Event, Infallible>(
                Event::default().comment("daemon not connected; no live events"),
            )
        })),
        Some(tx) => {
            let rx = tx.subscribe();
            Box::pin(stream::unfold(rx, |mut rx| async move {
                match rx.recv().await {
                    Ok(json_str) => {
                        let evt = Event::default().data(json_str);
                        Some((Ok::<Event, Infallible>(evt), rx))
                    }
                    Err(_) => None,
                }
            }))
        }
    };
    Sse::new(st).keep_alive(KeepAlive::default())
}
