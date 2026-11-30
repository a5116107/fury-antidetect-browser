// SPDX-License-Identifier: AGPL-3.0-or-later
//! One bounded protocol for both native Linux and Windows→WSL device workers.
use super::model::{Action, Launch};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MAX_MESSAGE: usize = 12 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Message {
    Hello {
        launch: Launch,
    },
    Frame {
        data: String,
    },
    Call {
        id: u64,
        action: Action,
    },
    Reply {
        id: u64,
        result: Option<serde_json::Value>,
        error: Option<String>,
    },
    Event {
        state: String,
    },
    Failed {
        code: String,
    },
}

pub async fn read<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Option<Message>> {
    let mut length = [0; 4];
    if reader.read(&mut length[..1]).await? == 0 {
        return Ok(None);
    }
    tokio::time::timeout(
        std::time::Duration::from_secs(15),
        reader.read_exact(&mut length[1..]),
    )
    .await??;
    let length = u32::from_be_bytes(length) as usize;
    ensure!((2..=MAX_MESSAGE).contains(&length), "device.protocol");
    let mut bytes = vec![0; length];
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        reader.read_exact(&mut bytes),
    )
    .await??;
    Ok(Some(
        serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("device.protocol"))?,
    ))
}
pub async fn write<W: AsyncWrite + Unpin>(writer: &mut W, message: &Message) -> Result<()> {
    let bytes = serde_json::to_vec(message)?;
    ensure!(bytes.len() <= MAX_MESSAGE, "device.protocol");
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        writer.write_u32(bytes.len() as u32).await?;
        writer.write_all(&bytes).await?;
        writer.flush().await
    })
    .await??;
    Ok(())
}

/// Reads own their partially consumed frame until completion. Callers select
/// on this bounded channel, never cancel a length-prefixed read midway.
pub async fn receive<R: AsyncRead + Unpin>(
    mut reader: R,
    send: tokio::sync::mpsc::Sender<Result<Option<Message>>>,
) {
    loop {
        let value = read(&mut reader).await;
        let end = !matches!(&value, Ok(Some(_)));
        if send.send(value).await.is_err() || end {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn fragmented_messages_roundtrip_and_eof_is_explicit() {
        let (mut a, mut b) = tokio::io::duplex(32);
        let writer = tokio::spawn(async move {
            write(
                &mut a,
                &Message::Call {
                    id: 1,
                    action: Action::Status,
                },
            )
            .await
            .unwrap();
        });
        assert!(matches!(
            read(&mut b).await.unwrap(),
            Some(Message::Call {
                id: 1,
                action: Action::Status
            })
        ));
        writer.await.unwrap();
        assert!(read(&mut b).await.unwrap().is_none());
    }
    #[tokio::test]
    async fn rejects_oversized_and_truncated_input_before_allocation() {
        for bytes in [vec![0, 192, 0, 1], vec![0, 0, 0, 20, b'{']] {
            let (mut a, mut b) = tokio::io::duplex(64);
            a.write_all(&bytes).await.unwrap();
            drop(a);
            assert!(read(&mut b).await.is_err());
        }
    }
    #[tokio::test]
    async fn concurrent_events_do_not_cancel_partial_wire_frames() {
        let (mut a, b) = tokio::io::duplex(4);
        let (send, mut received) = tokio::sync::mpsc::channel(2);
        let reader = tokio::spawn(receive(b, send));
        let writer = tokio::spawn(async move {
            let bytes = serde_json::to_vec(&Message::Call {
                id: 91,
                action: Action::Status,
            })
            .unwrap();
            a.write_all(&(bytes.len() as u32).to_be_bytes())
                .await
                .unwrap();
            for byte in bytes {
                a.write_all(&[byte]).await.unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
        });
        let mut ticks = tokio::time::interval(std::time::Duration::from_millis(1));
        let mut n = 0;
        loop {
            tokio::select! {value=received.recv()=>{assert!(matches!(value.unwrap().unwrap(),Some(Message::Call{id:91,..})));break;},_=ticks.tick()=>{n+=1;}}
        }
        assert!(n > 3);
        writer.await.unwrap();
        reader.await.unwrap();
    }
}
