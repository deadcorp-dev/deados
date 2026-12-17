//! One already-associated peer. The transport owns its RX buffers and
//! reports each asynchronous transmit with a unique ticket for this link.
use super::{Client, DataLink, Reply, frames};

pub struct Station {
    client: Client,
    ticket: u32,
    pending: Option<Reply>,
    link: Option<DataLink>,
}

impl Client {
    pub fn station(self) -> Station {
        Station {
            client: self,
            ticket: 0,
            pending: None,
            link: None,
        }
    }
}

impl Station {
    /// Prepare a single non-QoS To DS EAPOL reply without an FCS.
    /// No arbitrary destination or caller-supplied frame is transmitted.
    /// The caller must complete even an aborted submission as failed.
    pub fn reply(&mut self, frame: &[u8], out: &mut [u8]) -> Option<(u32, usize)> {
        if self.pending.is_some() || out.len() < 32 + super::wire::REPLY {
            return None;
        }
        let ticket = self.ticket.checked_add(1)?;
        let payload = frames::eapol(frame, &self.client.local, &self.client.ap)?;
        let reply = self.client.receive(self.client.ap, payload)?;
        let len = 32 + reply.bytes().len();
        out[..32].copy_from_slice(&frames::header(&self.client.local, &self.client.ap));
        out[32..len].copy_from_slice(reply.bytes());
        self.pending = Some(reply);
        self.ticket = ticket;
        Some((ticket, len))
    }

    /// Ignore stale or duplicate completions. A failure permits a new
    /// response to a peer retry but cannot activate or replace keys.
    pub fn complete(&mut self, ticket: u32, acknowledged: bool) -> bool {
        if ticket != self.ticket {
            return false;
        }
        let Some(reply) = self.pending.take() else {
            return false;
        };
        if acknowledged
            && self.link.is_none()
            && let Some(keys) = self.client.transmitted(&reply)
        {
            self.link = Some(keys.install());
        }
        true
    }

    /// Transfer the installed keys and replay counters without keeping
    /// the handshake transcript or signing keys in the live receiver.
    pub fn into_data(self) -> Option<DataLink> {
        self.link
    }

    pub fn data(&mut self) -> Option<&mut DataLink> {
        self.link.as_mut()
    }
}
