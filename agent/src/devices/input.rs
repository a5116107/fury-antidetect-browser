// SPDX-License-Identifier: AGPL-3.0-or-later
//! UTF-8 only. No shell arguments, network listeners or automatic replay.
use anyhow::{ensure, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MAGIC: &[u8; 4] = b"FIP1";
pub fn validate(text: &str) -> Result<()> {
    ensure!(
        !text.is_empty() && text.len() <= 16384 && text.chars().count() <= 4096
            && text.chars().all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t')),
        "device.inputInvalid"
    );
    Ok(())
}
pub async fn send(port: u16, text: &str) -> Result<()> {
    validate(text)?;
    let request = uuid::Uuid::now_v7();
    let operation = async {
        let mut socket = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await.map_err(|_| anyhow::anyhow!("device.inputUnavailable"))?;
        let transfer = async {
            socket.write_all(MAGIC).await?;
            socket.write_all(request.as_bytes()).await?;
            socket.write_u32(text.len() as u32).await?;
            socket.write_all(text.as_bytes()).await?;
            let mut reply = [0; 21];socket.read_exact(&mut reply).await?;
            ensure!(&reply[..4] == MAGIC && &reply[4..20] == request.as_bytes(), "device.inputUnconfirmed");
            Ok::<_,anyhow::Error>(reply[20])
        }.await.map_err(|_| anyhow::anyhow!("device.inputUnconfirmed"))?;
        match transfer {
            0 => Ok(()),
            1 => anyhow::bail!("device.noEditor"),
            2 => anyhow::bail!("device.inputRejected"),
            3 => anyhow::bail!("device.inputInvalid"),
            _ => anyhow::bail!("device.inputUnconfirmed"),
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(8), operation).await
        .map_err(|_| anyhow::anyhow!("device.inputUnconfirmed"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_limits_and_controls_match_the_native_protocol() {
        assert!(validate("中文 日本語 العربية café 🙂\n\t\r 'quotes' $(); \\ %s").is_ok());
        assert!(validate(&"🙂".repeat(4096)).is_ok());
        for value in [String::new(), "🙂".repeat(4097), "x".repeat(4097), "secret\0suffix".into(), "\u{7f}".into()] {
            assert!(validate(&value).is_err());
        }
    }
    #[tokio::test]
    async fn actual_loopback_acknowledgement_is_correlated_and_never_replayed() {
        for (code,corrupt,expected) in [(0,false,None),(1,false,Some("device.noEditor")),(2,false,Some("device.inputRejected")),(4,false,Some("device.inputUnconfirmed")),(0,true,Some("device.inputUnconfirmed"))] {
            let listener=tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,0)).await.unwrap();
            let port=listener.local_addr().unwrap().port();
            let server=tokio::spawn(async move {
                let (mut stream,_)=listener.accept().await.unwrap();
                let mut header=[0;24];stream.read_exact(&mut header).await.unwrap();
                assert_eq!(&header[..4],MAGIC);
                let mut text=vec![0;u32::from_be_bytes(header[20..24].try_into().unwrap()) as usize];stream.read_exact(&mut text).await.unwrap();
                assert_eq!(String::from_utf8(text).unwrap(),"中文🙂 literal $()");
                let mut response=header[..20].to_vec();if corrupt{response[5]^=1;}response.push(code);
                stream.write_all(&response).await.unwrap();
                assert!(tokio::time::timeout(std::time::Duration::from_millis(40),listener.accept()).await.is_err(),"No automatic resend or second connection");
            });
            let result=send(port,"中文🙂 literal $()").await;
            match expected {Some(code)=>assert_eq!(result.unwrap_err().to_string(),code),None=>result.unwrap()}
            server.await.unwrap();
        }
    }
}
