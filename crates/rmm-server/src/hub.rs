//! In-memory registry of connected agents and live shell and remote desktop sessions.
//!
//! Single-node for now. To scale horizontally, swap this for a pub/sub
//! (Postgres LISTEN/NOTIFY or NATS) keyed by agent id.

use std::collections::HashMap;
use std::sync::RwLock;

use rmm_proto::ServerMsg;
use serde::Serialize;
use tokio::sync::{broadcast, mpsc, oneshot};
use uuid::Uuid;

/// Something the dashboard should redraw: pushed to browsers over `/api/events`.
///
/// `client_id` scopes delivery: users only get events for clients they can see. `None`
/// carries no data about any one client and goes to everyone.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// Came online, went offline, or sent fresh metrics.
    Agent {
        id: Uuid,
        #[serde(skip)]
        client_id: Uuid,
        online: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        last_metrics: Option<serde_json::Value>,
    },
    /// A job was created, changed status, or produced output (`output: true`).
    Job {
        id: Uuid,
        agent_id: Uuid,
        #[serde(skip)]
        client_id: Uuid,
        status: String,
        output: bool,
    },
    /// Many jobs changed at once (the housekeeping sweep): refetch job lists.
    Jobs,
    /// An alert opened, changed (acknowledged, fired again) or resolved.
    Alert {
        id: Uuid,
        /// None for an alert without an agent (a server-run uptime monitor's).
        agent_id: Option<Uuid>,
        #[serde(skip)]
        client_id: Uuid,
        /// open / acknowledged / resolved
        state: String,
    },
    /// The agent reported a new service list.
    Services {
        agent_id: Uuid,
        #[serde(skip)]
        client_id: Uuid,
    },
    /// An agent's patch state changed: a scan, an install's progress or result.
    Patches {
        agent_id: Uuid,
        #[serde(skip)]
        client_id: Uuid,
    },
    /// An agent's software state changed: a scan, a run's progress or result.
    Software {
        agent_id: Uuid,
        #[serde(skip)]
        client_id: Uuid,
    },
    /// An agent's protection state changed: a report, or a scan or update's progress.
    Security {
        agent_id: Uuid,
        #[serde(skip)]
        client_id: Uuid,
    },
    /// A site's network changed: a scan stored, a device read.
    Network {
        site_id: Uuid,
        #[serde(skip)]
        client_id: Uuid,
    },
    /// An agent reported its backup jobs.
    Backups {
        agent_id: Uuid,
        #[serde(skip)]
        client_id: Uuid,
    },
    /// An uptime monitor was checked or changed state.
    Monitor {
        id: Uuid,
        #[serde(skip)]
        client_id: Uuid,
    },
    /// A ticket was created or changed (fields, timeline).
    Ticket {
        id: Uuid,
        /// `None`: a triage ticket, only for users who see every client.
        #[serde(skip)]
        client_id: Option<Uuid>,
        /// Users who may not see a restricted board don't hear about its tickets (`None`: any board).
        #[serde(skip)]
        board_id: Option<Uuid>,
    },
    /// Who has a ticket open and who is replying (`api::tickets::presence`, in memory only).
    TicketPresence {
        id: Uuid,
        #[serde(skip)]
        client_id: Option<Uuid>,
        #[serde(skip)]
        board_id: Option<Uuid>,
        /// `[{user_id, name, state, since}]`
        viewers: serde_json::Value,
    },
}

impl Event {
    pub fn client_id(&self) -> Option<Uuid> {
        match self {
            Event::Agent { client_id, .. }
            | Event::Job { client_id, .. }
            | Event::Alert { client_id, .. }
            | Event::Services { client_id, .. }
            | Event::Patches { client_id, .. }
            | Event::Software { client_id, .. }
            | Event::Security { client_id, .. }
            | Event::Network { client_id, .. }
            | Event::Monitor { client_id, .. }
            | Event::Backups { client_id, .. } => Some(*client_id),
            Event::Ticket { client_id, .. } | Event::TicketPresence { client_id, .. } => *client_id,
            Event::Jobs => None,
        }
    }

    /// Whether `u` may receive this event.
    pub fn visible_to(&self, u: &crate::auth::User) -> bool {
        if let Event::Ticket { board_id: Some(b), .. } | Event::TicketPresence { board_id: Some(b), .. } = self
            && !u.can_see_board(*b)
        {
            return false;
        }
        match self {
            // Clientless tickets are triage: only for users who see everything.
            Event::Ticket { client_id: None, .. } | Event::TicketPresence { client_id: None, .. } => u.scope().is_none(),
            ev => ev.client_id().is_none_or(|c| u.can_see_client(c)),
        }
    }
}

/// Outcome of a service start/stop/restart: `(ok, message)`.
pub type ControlResult = (bool, String);

#[derive(Clone)]
pub struct AgentHandle {
    pub conn_id: Uuid,
    pub tx: mpsc::Sender<ServerMsg>,
}

pub enum ShellEvent {
    Opened,
    Output(Vec<u8>),
    Closed(Option<String>),
}

struct ShellRoute {
    agent_id: Uuid,
    tx: mpsc::Sender<ShellEvent>,
}

pub enum DesktopEvent {
    Info { monitors: Vec<rmm_proto::desktop::Monitor>, monitor: u32 },
    Frame(rmm_proto::desktop::Frame),
    Closed(Option<String>),
}

/// Frames are paced by the browser's acks, so a well-behaved session never has more than
/// [`rmm_proto::desktop::FRAME_WINDOW`] queued. Room beyond that is for info and close.
const DESKTOP_QUEUE: usize = 8;

struct DesktopRoute {
    agent_id: Uuid,
    tx: mpsc::Sender<DesktopEvent>,
}

pub struct Hub {
    agents: RwLock<HashMap<Uuid, AgentHandle>>,
    shells: RwLock<HashMap<Uuid, ShellRoute>>,
    desktops: RwLock<HashMap<Uuid, DesktopRoute>>,
    /// Service control requests waiting for the agent's answer, with the agent asked.
    controls: std::sync::Mutex<HashMap<Uuid, (Uuid, oneshot::Sender<ControlResult>)>>,
    /// Telemetry queries waiting for the agent's answer.
    queries: std::sync::Mutex<HashMap<Uuid, (Uuid, oneshot::Sender<QueryResult>)>>,
    /// Tool requests (processes, files) waiting for the agent's answer.
    tools: std::sync::Mutex<HashMap<Uuid, (Uuid, oneshot::Sender<rmm_proto::tools::Reply>)>>,
    /// Directory operations waiting for the domain controller's answer.
    identity: std::sync::Mutex<HashMap<Uuid, (Uuid, oneshot::Sender<rmm_proto::identity::Reply>)>>,
    events: broadcast::Sender<Event>,
}

/// An agent's answer to a telemetry query: (events, truncated, error).
pub type QueryResult = (Vec<rmm_proto::telemetry::Event>, bool, Option<String>);

impl Default for Hub {
    fn default() -> Self {
        // A browser that falls this far behind gets a `resync` and refetches instead.
        let (events, _) = broadcast::channel(4096);
        Hub {
            agents: Default::default(),
            shells: Default::default(),
            desktops: Default::default(),
            controls: Default::default(),
            queries: Default::default(),
            tools: Default::default(),
            identity: Default::default(),
            events,
        }
    }
}

/// Point-in-time sizes for `/metrics`.
pub struct HubStats {
    pub agents: usize,
    /// Messages waiting in all agent send queues, and in the fullest one.
    pub queued: usize,
    pub queued_max: usize,
    pub capacity: usize,
    pub shells: usize,
    pub desktops: usize,
    pub subscribers: usize,
}

impl Hub {
    pub fn stats(&self) -> HubStats {
        let agents = self.agents.read().unwrap();
        let (mut queued, mut queued_max, mut capacity) = (0, 0, 0);
        for h in agents.values() {
            let q = h.tx.max_capacity() - h.tx.capacity();
            queued += q;
            queued_max = queued_max.max(q);
            capacity = h.tx.max_capacity();
        }
        HubStats {
            agents: agents.len(),
            queued,
            queued_max,
            capacity,
            shells: self.shells.read().unwrap().len(),
            desktops: self.desktops.read().unwrap().len(),
            subscribers: self.events.receiver_count(),
        }
    }

    /// Publishes to every open dashboard. Never blocks; a no-op when nobody is listening.
    pub fn publish(&self, ev: Event) {
        let _ = self.events.send(ev);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Registers a connection, returning the one it replaced (if the agent reconnected).
    pub fn register(&self, agent_id: Uuid, handle: AgentHandle) -> Option<AgentHandle> {
        self.agents.write().unwrap().insert(agent_id, handle)
    }

    /// Removes the agent only if `conn_id` is still the current connection. Returns true if
    /// the agent is now offline (false if a newer connection has replaced this one).
    pub fn unregister(&self, agent_id: Uuid, conn_id: Uuid) -> bool {
        let mut agents = self.agents.write().unwrap();
        match agents.get(&agent_id) {
            Some(h) if h.conn_id == conn_id => {
                agents.remove(&agent_id);
                true
            }
            Some(_) => false,
            // Kicked (agent deleted or re-enrolled) while this connection was open.
            None => true,
        }
    }

    /// Force-disconnect (e.g. agent deleted). Dropping the sender ends its writer task.
    pub fn kick(&self, agent_id: Uuid) {
        self.agents.write().unwrap().remove(&agent_id);
        self.drop_agent_shells(agent_id);
    }

    pub fn is_online(&self, agent_id: Uuid) -> bool {
        self.agents.read().unwrap().contains_key(&agent_id)
    }

    pub fn online_count(&self) -> usize {
        self.agents.read().unwrap().len()
    }

    /// Sends to a connected agent; returns false if it is offline or its queue is gone.
    pub async fn send(&self, agent_id: Uuid, msg: ServerMsg) -> bool {
        let tx = self.agents.read().unwrap().get(&agent_id).map(|h| h.tx.clone());
        let sent = match &tx {
            Some(tx) => tx.send(msg).await.is_ok(),
            None => false,
        };
        if !sent {
            crate::metrics::dropped(if tx.is_some() { "agent_queue_closed" } else { "agent_offline" });
        }
        sent
    }

    pub fn open_shell(&self, session_id: Uuid, agent_id: Uuid) -> mpsc::Receiver<ShellEvent> {
        let (tx, rx) = mpsc::channel(256);
        self.shells.write().unwrap().insert(session_id, ShellRoute { agent_id, tx });
        rx
    }

    pub fn close_shell(&self, session_id: Uuid) {
        self.shells.write().unwrap().remove(&session_id);
    }

    /// Delivers agent output to the dashboard socket that owns the session.
    /// Only accepted from the agent the session was opened on.
    pub async fn route_shell(&self, from_agent: Uuid, session_id: Uuid, ev: ShellEvent) {
        let tx = {
            let shells = self.shells.read().unwrap();
            shells.get(&session_id).filter(|r| r.agent_id == from_agent).map(|r| r.tx.clone())
        };
        if let Some(tx) = tx {
            let _ = tx.send(ev).await;
        }
    }

    pub fn open_desktop(&self, session_id: Uuid, agent_id: Uuid) -> mpsc::Receiver<DesktopEvent> {
        let (tx, rx) = mpsc::channel(DESKTOP_QUEUE);
        self.desktops.write().unwrap().insert(session_id, DesktopRoute { agent_id, tx });
        rx
    }

    pub fn close_desktop(&self, session_id: Uuid) {
        self.desktops.write().unwrap().remove(&session_id);
    }

    /// Delivers agent output to the browser that owns the desktop session, only from the
    /// agent it was opened on. Never waits: this runs on the agent's read loop, and a full
    /// queue means the browser isn't pacing the stream (or can't keep up with its own acks).
    /// Such a session is dropped, which ends the browser socket and closes it on the agent.
    pub fn route_desktop(&self, from_agent: Uuid, session_id: Uuid, ev: DesktopEvent) {
        let mut desktops = self.desktops.write().unwrap();
        let Some(r) = desktops.get(&session_id).filter(|r| r.agent_id == from_agent) else { return };
        if let Err(mpsc::error::TrySendError::Full(_)) = r.tx.try_send(ev) {
            crate::metrics::dropped("desktop_queue_full");
            desktops.remove(&session_id);
        }
    }

    /// Registers a pending service control request; the receiver gets the agent's answer.
    pub fn await_control(&self, request_id: Uuid, agent_id: Uuid) -> oneshot::Receiver<ControlResult> {
        let (tx, rx) = oneshot::channel();
        self.controls.lock().unwrap().insert(request_id, (agent_id, tx));
        rx
    }

    pub fn forget_control(&self, request_id: Uuid) {
        self.controls.lock().unwrap().remove(&request_id);
    }

    /// Delivers an answer, only from the agent that was asked.
    pub fn complete_control(&self, from_agent: Uuid, request_id: Uuid, result: ControlResult) {
        let mut controls = self.controls.lock().unwrap();
        if controls.get(&request_id).is_some_and(|(a, _)| *a == from_agent)
            && let Some((_, tx)) = controls.remove(&request_id)
        {
            let _ = tx.send(result);
        }
    }

    pub fn await_query(&self, request_id: Uuid, agent_id: Uuid) -> oneshot::Receiver<QueryResult> {
        let (tx, rx) = oneshot::channel();
        self.queries.lock().unwrap().insert(request_id, (agent_id, tx));
        rx
    }

    pub fn forget_query(&self, request_id: Uuid) {
        self.queries.lock().unwrap().remove(&request_id);
    }

    pub fn complete_query(&self, from_agent: Uuid, request_id: Uuid, result: QueryResult) {
        let mut q = self.queries.lock().unwrap();
        if q.get(&request_id).is_some_and(|(a, _)| *a == from_agent)
            && let Some((_, tx)) = q.remove(&request_id)
        {
            let _ = tx.send(result);
        }
    }

    /// Sends a tool request and waits up to `timeout` for the answer. Errors read as messages
    /// for the person who asked.
    pub async fn tool(
        &self,
        agent_id: Uuid,
        request: rmm_proto::tools::Request,
        timeout: std::time::Duration,
    ) -> Result<rmm_proto::tools::Reply, String> {
        let request_id = Uuid::new_v4();
        let (tx, rx) = oneshot::channel();
        self.tools.lock().unwrap().insert(request_id, (agent_id, tx));
        if !self.send(agent_id, ServerMsg::Tool { request_id, request }).await {
            self.tools.lock().unwrap().remove(&request_id);
            return Err("the agent is offline".into());
        }
        let res = tokio::time::timeout(timeout, rx).await;
        self.tools.lock().unwrap().remove(&request_id);
        match res {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(_)) => Err("the agent disconnected".into()),
            Err(_) => Err(format!("the agent didn't answer within {} seconds", timeout.as_secs())),
        }
    }

    pub fn complete_tool(&self, from_agent: Uuid, request_id: Uuid, reply: rmm_proto::tools::Reply) {
        let mut t = self.tools.lock().unwrap();
        if t.get(&request_id).is_some_and(|(a, _)| *a == from_agent)
            && let Some((_, tx)) = t.remove(&request_id)
        {
            let _ = tx.send(reply);
        }
    }

    /// Sends a directory operation to a domain controller's agent and waits up to `timeout`
    /// for the answer, like [`Hub::tool`].
    pub async fn identity(&self, agent_id: Uuid, op: rmm_proto::identity::Op, timeout: std::time::Duration) -> Result<rmm_proto::identity::Reply, String> {
        let request_id = Uuid::new_v4();
        let (tx, rx) = oneshot::channel();
        self.identity.lock().unwrap().insert(request_id, (agent_id, tx));
        if !self.send(agent_id, ServerMsg::Identity { request_id, op }).await {
            self.identity.lock().unwrap().remove(&request_id);
            return Err("the domain controller's agent is offline".into());
        }
        let res = tokio::time::timeout(timeout, rx).await;
        self.identity.lock().unwrap().remove(&request_id);
        match res {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(_)) => Err("the domain controller's agent disconnected".into()),
            Err(_) => Err(format!("the domain controller's agent didn't answer within {} seconds", timeout.as_secs())),
        }
    }

    pub fn complete_identity(&self, from_agent: Uuid, request_id: Uuid, reply: rmm_proto::identity::Reply) {
        let mut t = self.identity.lock().unwrap();
        if t.get(&request_id).is_some_and(|(a, _)| *a == from_agent)
            && let Some((_, tx)) = t.remove(&request_id)
        {
            let _ = tx.send(reply);
        }
    }

    /// Agent went away: tell every open terminal and desktop session for it.
    pub fn drop_agent_shells(&self, agent_id: Uuid) {
        self.desktops.write().unwrap().retain(|_, r| {
            if r.agent_id == agent_id {
                let _ = r.tx.try_send(DesktopEvent::Closed(Some("agent disconnected".into())));
                false
            } else {
                true
            }
        });
        let mut shells = self.shells.write().unwrap();
        shells.retain(|_, r| {
            if r.agent_id == agent_id {
                let _ = r.tx.try_send(ShellEvent::Closed(Some("agent disconnected".into())));
                false
            } else {
                true
            }
        });
    }
}
