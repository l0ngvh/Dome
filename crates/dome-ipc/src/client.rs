use std::io::{BufRead, BufReader, Write};

use anyhow::Context;
use interprocess::local_socket::{Name, Stream, traits::Stream as _};
use serde::de::DeserializeOwned;

use crate::action::{Action, IpcMessage, Query};
use crate::response::Response;
use crate::socket::socket_name;

#[derive(Default)]
pub struct DomeClient;

impl DomeClient {
    pub fn ping(&self) -> bool {
        interprocess::local_socket::Stream::connect(socket_name()).is_ok()
    }

    /// Success means the request was sent, not that the action executed.
    pub fn action(&self, action: &Action) -> anyhow::Result<()> {
        self.send(
            socket_name(),
            &IpcMessage::Action {
                action: action.clone(),
            },
        )
        .map(|_| ())
    }

    /// Success means the request was sent, not that the layout was saved.
    pub fn save_layout(&self) -> anyhow::Result<()> {
        self.send(socket_name(), &IpcMessage::SaveLayout)
            .map(|_| ())
    }

    /// Success means the request was sent, not that the layout was applied.
    pub fn apply_layout(&self) -> anyhow::Result<()> {
        self.send(socket_name(), &IpcMessage::ApplyLayout)
            .map(|_| ())
    }

    pub fn query<T: DeserializeOwned>(&self, query: &Query) -> anyhow::Result<T> {
        let stream = self.send(
            socket_name(),
            &IpcMessage::Query {
                query: query.clone(),
            },
        )?;
        read_response(&stream)
    }

    fn send(&self, name: Name<'_>, msg: &IpcMessage) -> anyhow::Result<Stream> {
        let mut stream = Stream::connect(name).context("connect to dome socket")?;
        let json = serde_json::to_string(msg).context("serialize request")?;
        writeln!(stream, "{json}").context("write request")?;
        Ok(stream)
    }
}

fn read_response<T: DeserializeOwned>(stream: &Stream) -> anyhow::Result<T> {
    let mut response = String::new();
    BufReader::new(stream)
        .read_line(&mut response)
        .context("read response")?;
    let response: Response =
        serde_json::from_str(response.trim()).context("decode response envelope")?;
    serde_json::from_value(response.into_data()).context("decode query response")
}
