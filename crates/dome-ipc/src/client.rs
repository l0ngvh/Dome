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

#[cfg(test)]
mod tests {
    use super::*;
    use interprocess::local_socket::{
        GenericFilePath, ListenerOptions, ToFsName, traits::Listener,
    };
    use std::sync::{
        atomic::{AtomicU32, Ordering},
        mpsc,
    };
    use std::time::Duration;

    #[test]
    fn send_commands_completes_without_reading_response() {
        for message in [
            IpcMessage::Action {
                action: Action::Exit,
            },
            IpcMessage::SaveLayout,
            IpcMessage::ApplyLayout,
        ] {
            let (listener, name) = listener();
            let expected = serde_json::to_value(&message).unwrap();
            let (received, request) = mpsc::channel();
            let (release, released) = mpsc::channel();
            let peer = std::thread::spawn(move || {
                let stream = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                received.send(line).unwrap();
                released.recv_timeout(Duration::from_secs(15)).unwrap();
                drop(stream);
            });
            let (completed, completion) = mpsc::channel();
            let client = std::thread::spawn(move || {
                completed
                    .send(DomeClient.send(name, &message).map(drop))
                    .unwrap();
            });
            let request = request.recv_timeout(Duration::from_secs(5));
            let result = completion.recv_timeout(Duration::from_secs(5));
            release.send(()).unwrap();
            peer.join().unwrap();
            client.join().unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&request.unwrap()).unwrap(),
                expected
            );
            result.expect("command waited for a response").unwrap();
        }
    }

    #[test]
    fn query_reads_response_envelope_without_waiting_for_eof() {
        for (query, response) in [
            (Query::Workspaces, Response::ok(serde_json::json!([]))),
            (
                Query::Monitors,
                Response::ok(serde_json::json!([{ "unique_name": "Display" }])),
            ),
        ] {
            let (listener, name) = listener();
            let expected = response.clone().into_data();
            let expected_request = serde_json::to_value(IpcMessage::Query {
                query: query.clone(),
            })
            .unwrap();
            let (completed, completion) = mpsc::channel();
            let (release, released) = mpsc::channel();
            let peer = std::thread::spawn(move || {
                let mut stream = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&line).unwrap(),
                    expected_request
                );
                writeln!(stream, "{}", serde_json::to_string(&response).unwrap()).unwrap();
                released.recv_timeout(Duration::from_secs(15)).unwrap();
                drop(stream);
            });
            let client = std::thread::spawn(move || {
                let result = DomeClient
                    .send(name, &IpcMessage::Query { query })
                    .and_then(|stream| read_response::<serde_json::Value>(&stream));
                completed.send(result).unwrap();
            });
            let result = completion.recv_timeout(Duration::from_secs(5));
            release.send(()).unwrap();
            peer.join().unwrap();
            client.join().unwrap();
            let result = result.expect("query did not read its response");
            assert_eq!(result.unwrap(), expected);
        }
    }

    #[test]
    fn query_decodes_typed_payload_and_preserves_error_context() {
        for (response, expected) in [
            (
                b"{\"status\":\"ok\",\"data\":[\"Display\"]}\n".as_slice(),
                Ok(vec!["Display".to_owned()]),
            ),
            (
                b"{\"status\":\"ok\",\"data\":42}\n".as_slice(),
                Err("decode query response"),
            ),
            (b"not json\n".as_slice(), Err("decode response envelope")),
            (b"".as_slice(), Err("decode response envelope")),
            (b"\xff\n".as_slice(), Err("read response")),
        ] {
            let (listener, name) = listener();
            let peer = std::thread::spawn(move || {
                let mut stream = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                stream.write_all(response).unwrap();
            });
            let (completed, completion) = mpsc::channel();
            let client = std::thread::spawn(move || {
                let result = DomeClient
                    .send(
                        name,
                        &IpcMessage::Query {
                            query: Query::Monitors,
                        },
                    )
                    .and_then(|stream| read_response::<Vec<String>>(&stream));
                completed.send(result).unwrap();
            });
            let result = completion
                .recv_timeout(Duration::from_secs(5))
                .expect("query did not finish reading its response");
            peer.join().unwrap();
            client.join().unwrap();
            match expected {
                Ok(payload) => assert_eq!(result.unwrap(), payload),
                Err(context) => assert_eq!(result.unwrap_err().to_string(), context),
            }
        }
    }

    fn listener() -> (interprocess::local_socket::Listener, Name<'static>) {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let number = COUNTER.fetch_add(1, Ordering::Relaxed);
        let process = std::process::id();
        #[cfg(unix)]
        let path = std::env::temp_dir().join(format!("dome-client-test-{process}-{number}.sock"));
        #[cfg(windows)]
        let path =
            std::path::PathBuf::from(format!(r"\\.\pipe\dome-client-test-{process}-{number}"));
        let name = path.to_fs_name::<GenericFilePath>().unwrap();
        let listener = ListenerOptions::new()
            .name(name.clone())
            .create_sync()
            .unwrap();
        (listener, name)
    }
}
