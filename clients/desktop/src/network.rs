//! Keep all HTTP work off the UI thread. The newest read for a particular
//! view wins, even if an older request had already queued its reply. A write
//! stays bound to the original Target, revision, body and idempotency key.
use airstrike_sdk::{Client, Error};
use eframe::egui::Context;
use std::{collections::HashMap, rc::Rc, sync::mpsc};
use tokio::task::AbortHandle;
use uuid::Uuid;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum Slot {
    Login,
    Targets,
    Snapshot,
    Events,
    Bindings,
    Members,
    Revisions,
    Revision,
    Preview,
    Matrix,
    Run,
    OlderRuns,
    ClosedRun,
    History,
    Logs,
    Report,
    Replay,
    Calibration,
    ReferenceHistory,
    Artifact,
    Export,
    Incidents,
    Models,
    Messages,
    Write,
}

type Apply<S> = Box<dyn FnOnce(&mut S) + Send>;
type Retry<S> = Rc<dyn Fn(&mut Network<S>)>;

pub struct Reply<S> {
    pub slot: Slot,
    pub result: Result<Apply<S>, Error>,
    ticket: u64,
}

pub struct Network<S> {
    ctx: Context,
    client: Client,
    tx: mpsc::Sender<Reply<S>>,
    rx: mpsc::Receiver<Reply<S>>,
    pending: HashMap<Slot, (u64, AbortHandle)>,
    ticket: u64,
    write: Option<(Uuid, Retry<S>)>,
}

impl<S: 'static> Network<S> {
    pub fn new(ctx: &Context, client: Client) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            ctx: ctx.clone(),
            client,
            tx,
            rx,
            pending: HashMap::new(),
            ticket: 0,
            write: None,
        }
    }

    pub fn reset(&mut self) {
        for (_, (_, handle)) in self.pending.drain() {
            handle.abort()
        }
        self.write = None;
        (self.tx, self.rx) = mpsc::channel();
        // Discard egui's cached text selections and undo history as well.
        self.ctx.memory_mut(|memory| memory.data.clear());
    }

    pub fn busy(&self, slot: Slot) -> bool {
        self.pending.contains_key(&slot)
    }

    pub fn has_credentials(&self) -> bool {
        self.client.has_credentials()
    }

    pub fn cancel(&mut self, slot: Slot) {
        if let Some((_, task)) = self.pending.remove(&slot) {
            task.abort();
        }
    }

    fn issue<R, F>(&mut self, slot: Slot, future: F, apply: impl FnOnce(&mut S, R) + Send + 'static)
    where
        R: Send + 'static,
        F: Future<Output = Result<R, Error>> + Send + 'static,
    {
        self.cancel(slot);
        self.ticket += 1;
        let ticket = self.ticket;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let task = tokio::spawn(async move {
            let result = future
                .await
                .map(|data| Box::new(move |state: &mut S| apply(state, data)) as Apply<S>);
            if tx
                .send(Reply {
                    slot,
                    ticket,
                    result,
                })
                .is_ok()
            {
                ctx.request_repaint();
            }
        });
        self.pending.insert(slot, (ticket, task.abort_handle()));
    }

    pub fn read<R, F>(
        &mut self,
        slot: Slot,
        request: impl FnOnce(Client) -> F,
        apply: impl FnOnce(&mut S, R) + Send + 'static,
    ) where
        R: Send + 'static,
        F: Future<Output = Result<R, Error>> + Send + 'static,
    {
        assert_ne!(slot, Slot::Write);
        self.issue(slot, request(self.client.clone()), apply);
    }

    pub fn submit<R, F>(
        &mut self,
        request: impl FnOnce(Client) -> F + Clone + 'static,
        apply: impl FnOnce(&mut S, R) + Clone + Send + 'static,
    ) where
        R: Send + 'static,
        F: Future<Output = Result<R, Error>> + Send + 'static,
    {
        if self.write.is_some() {
            return;
        }
        let key = Uuid::new_v4();
        self.write = Some((
            key,
            Rc::new(move |network| {
                let client = network.client.with_key(key);
                network.issue(Slot::Write, request.clone()(client), apply.clone());
            }),
        ));
        self.retry();
    }

    pub fn retry(&mut self) {
        if !self.busy(Slot::Write)
            && let Some((_, retry)) = self.write.clone()
        {
            retry(self);
        }
    }

    pub fn write_key(&self) -> Option<Uuid> {
        self.write.as_ref().map(|(key, _)| *key)
    }

    pub fn poll(&mut self) -> Option<Reply<S>> {
        while let Ok(reply) = self.rx.try_recv() {
            if self.pending.get(&reply.slot).map(|(id, _)| *id) != Some(reply.ticket) {
                continue;
            }
            self.pending.remove(&reply.slot);
            if reply.slot == Slot::Write && !reply.result.as_ref().is_err_and(|e| e.is_uncertain())
            {
                self.write = None;
            }
            return Some(reply);
        }
        None
    }
}

impl<S> Drop for Network<S> {
    fn drop(&mut self) {
        for (_, handle) in self.pending.values() {
            handle.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network() -> Network<String> {
        Network::new(
            &Context::default(),
            Client::new(airstrike_sdk::DEFAULT_URL, "test-only-token").unwrap(),
        )
    }

    #[tokio::test]
    async fn replacing_a_read_also_rejects_already_queued_results() {
        let mut net = network();
        for value in ["first", "second"] {
            net.read(
                Slot::Logs,
                |_| async move { Ok(value) },
                |s, word| s.push_str(word),
            );
            tokio::task::yield_now().await;
        }
        let mut state = String::new();
        let receipt = net.poll().unwrap();
        receipt.result.unwrap()(&mut state);
        assert_eq!(state, "second");
        assert!(net.poll().is_none());
    }

    #[tokio::test]
    async fn target_switch_drops_inflight_and_queued_replies() {
        let mut net = network();
        net.read(
            Slot::Snapshot,
            |_| async { Ok(()) },
            |_, _| panic!("old Target"),
        );
        tokio::task::yield_now().await;
        net.read(
            Slot::Events,
            |_| async { Ok(()) },
            |_, _| panic!("old stream"),
        );
        net.reset();
        tokio::task::yield_now().await;
        assert!(net.poll().is_none());
        assert!(!net.busy(Slot::Snapshot));
        assert!(!net.busy(Slot::Events));
    }

    #[tokio::test]
    async fn pending_write_stays_pending_until_the_receipt_is_applied() {
        let mut net = network();
        net.submit(
            |_| async { Ok("accepted") },
            |state, word| state.push_str(word),
        );
        let first = net.write_key().unwrap();
        net.submit(|_| async { Ok("duplicate") }, |_, _| panic!("duplicate"));
        assert_eq!(net.write_key(), Some(first));
        tokio::task::yield_now().await;
        let mut state = String::new();
        net.poll().unwrap().result.unwrap()(&mut state);
        assert_eq!(state, "accepted");
        assert_eq!(net.write_key(), None);
    }

    #[tokio::test]
    async fn uncertain_delivery_requires_manual_reconciliation_with_the_same_key() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let mut net = Network::new(
            &Context::default(),
            Client::new(&url, "test-only-token").unwrap(),
        );
        let server = tokio::spawn(async move {
            let mut requests = Vec::new();
            for attempt in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut data = Vec::new();
                while !data.ends_with(b"}") {
                    let byte = socket.read_u8().await.unwrap();
                    data.push(byte);
                }
                requests.push(String::from_utf8(data).unwrap());
                if attempt == 1 {
                    socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await.unwrap();
                }
            }
            requests
        });
        let draft = airstrike_model::CreateTarget {
            name: "first".into(),
            ..Default::default()
        };
        net.submit(
            move |client| async move { client.create_target(&draft).await },
            |state: &mut bool, _| *state = true,
        );
        let key = net.write_key().unwrap();
        let mut applied = false;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            for attempt in 0..2 {
                let receipt = loop {
                    if let Some(reply) = net.poll() {
                        break reply;
                    }
                    tokio::task::yield_now().await;
                };
                if attempt == 0 {
                    assert!(receipt.result.is_err_and(|error| error.is_uncertain()));
                    assert_eq!(net.write_key(), Some(key));
                    assert!(!net.busy(Slot::Write));
                    net.retry();
                } else {
                    receipt.result.unwrap()(&mut applied);
                }
            }
        })
        .await
        .unwrap();
        let requests = server.await.unwrap();
        assert!(applied);
        assert_eq!(requests[0], requests[1]);
        assert!(requests[0].contains(&key.to_string()));
        assert!(net.write_key().is_none());
    }
}
