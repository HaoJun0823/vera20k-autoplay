// SPDX-License-Identifier: GPL-3.0-only
//! Blocking loopback transport for the experimental spatial replica. Its
//! owner must run on an I/O worker, never on the GUI or simulation thread.
//! The diagnostic gateway is not an Internet-facing player protocol.

use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::json;

use super::spatial_replica::{ExpectedWorld, MAX_REPLY_BYTES, Order, OrderReply, Rect, Replica};

pub struct Connection {
    base: String,
    authorization: String,
    agent: ureq::Agent,
    expected: ExpectedWorld,
    replica: Replica,
    view_current: bool,
    last_sequence: u64,
    last_order_tick: u64,
    // A dropped response may hide a successfully queued command. Never
    // automatically retry or allow later orders to conceal this uncertainty.
    uncertain_order: bool,
}

impl Connection {
    pub fn new(address: SocketAddr, token: &str, expected: ExpectedWorld) -> Result<Self, String> {
        if address.ip() != std::net::IpAddr::V4(Ipv4Addr::LOCALHOST) || address.port() == 0
            || token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) || !expected.valid()
        {
            return Err("invalid spatial loopback capability or world identity".into());
        }
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .into();
        Ok(Self {
            base: format!("http://{address}"), authorization: format!("Bearer {token}"), agent,
            expected, replica: Replica::default(), view_current: false,
            last_sequence: 0, last_order_tick: 0, uncertain_order: false,
        })
    }

    fn post<T: DeserializeOwned>(&self, path: &str, body: serde_json::Value) -> Result<T, String> {
        let url = format!("{}{path}", self.base);
        let mut response = self.agent.post(&url)
            .header("Authorization", &self.authorization)
            .send_json(body)
            // Do not include transport diagnostics that may contain credentials.
            .map_err(|_| "spatial gateway transport failed".to_owned())?;
        if response.status().as_u16() != 200 {
            return Err(format!("spatial gateway returned HTTP {}", response.status().as_u16()));
        }
        let mut bytes = Vec::new();
        response.body_mut().as_reader().take((MAX_REPLY_BYTES + 1) as u64)
            .read_to_end(&mut bytes).map_err(|_| "spatial gateway response incomplete".to_owned())?;
        if bytes.len() > MAX_REPLY_BYTES { return Err("spatial gateway response exceeds budget".into()); }
        serde_json::from_slice(&bytes).map_err(|_| "invalid spatial gateway response".into())
    }

    pub fn replica(&self) -> &Replica { &self.replica }
    pub fn order_uncertain(&self) -> bool { self.uncertain_order }

    /// A failed poll leaves the old picture untouched and disables orders
    /// until a successful poll. An unacknowledged server baseline is repaired
    /// by the gateway's next full response; there is no blind delta apply.
    pub fn poll(&mut self, rect: Rect) -> Result<&Replica, String> {
        self.view_current = false;
        if !rect.valid(self.expected.width, self.expected.height) {
            return Err("invalid spatial interest".into());
        }
        let patch = self.post("/view", json!({"rect": rect, "baseline": self.replica.baseline()}))?;
        self.replica.apply(&self.expected, rect, patch).map_err(str::to_owned)?;
        self.view_current = true;
        Ok(&self.replica)
    }

    /// Call only after the local content handshake. A successful queued
    /// response is admission, not execution; the subsequent picture is the
    /// evidence for the outcome. An explicit nonfatal refusal is not retried.
    pub fn issue(&mut self, order: &Order) -> Result<OrderReply, String> {
        if self.uncertain_order { return Err("previous order outcome is uncertain; stop this attachment".into()); }
        if !self.view_current { return Err("no current verified spatial view".into()); }
        let view_tick = self.replica.header().ok_or("missing spatial header")?.tick;
        self.uncertain_order = true;
        let reply: OrderReply = self.post("/request", json!({"cmd": "order", "order": order}))?;
        match &reply {
            OrderReply::Queued { tick, sequence } if *tick >= view_tick && *tick >= self.last_order_tick
                && *tick <= 9_007_199_254_740_991 && *sequence > self.last_sequence && *sequence <= 9_007_199_254_740_991 => {
                self.last_sequence = *sequence;
                self.last_order_tick = *tick;
            }
            OrderReply::Error { fatal: false, .. } => {}
            _ => return Err("invalid or fatal spatial order receipt; outcome uncertain".into()),
        }
        self.uncertain_order = false;
        Ok(reply)
    }
}
