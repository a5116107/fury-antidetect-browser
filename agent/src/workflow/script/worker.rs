// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pipe-owned interpreter supervisor. No source files, environment secrets or shell.
use std::{process::Stdio,time::Duration};
use serde_json::{json,Value};
use tokio::io::{AsyncBufRead,AsyncBufReadExt,AsyncReadExt,AsyncWrite,AsyncWriteExt,BufReader};
use super::{error,clean_environment,Language,Runtime};

pub const MAX_FRAME:usize=64*1024;
pub const MAX_OUTPUT:usize=256*1024;
/// Partial frames belong to the connection, not to a cancellable select future.
pub struct Reader<R> { stream:R, pending:Vec<u8>, pub limit:usize }
impl<R:AsyncBufRead+Unpin> Reader<R> {
    pub fn new(stream:R,limit:usize)->Self {Self{stream,pending:Vec::new(),limit}}
    pub async fn packet(&mut self)->anyhow::Result<Option<Vec<u8>>> {
        loop {
            let buf=self.stream.fill_buf().await?;
            if buf.is_empty(){return if self.pending.is_empty(){Ok(None)}else{Err(error("script.protocol"))};}
            let count=buf.iter().position(|b|*b==b'\n').map(|i|i+1).unwrap_or(buf.len());
            if self.pending.len()+count>self.limit{return Err(error("script.outputLimit"));}
            self.pending.extend_from_slice(&buf[..count]);self.stream.consume(count);
            if self.pending.last()==Some(&b'\n'){return Ok(Some(std::mem::take(&mut self.pending)));}
        }
    }
}
async fn write_frame(writer:&mut (impl AsyncWrite+Unpin),line:&[u8])->anyhow::Result<()> {
    // An interpreter may stop reading while executing CPU-bound code. A pipe
    // write must not hide parent EOF forever or strand its process tree.
    tokio::time::timeout(Duration::from_secs(3),async {writer.write_all(line).await?;writer.flush().await})
        .await.map_err(|_|error("wf.timeout"))??;Ok(())
}
pub async fn send(writer:&mut (impl AsyncWrite+Unpin),value:&Value)->anyhow::Result<()> {
    let mut line=serde_json::to_vec(value)?;line.push(b'\n');write_frame(writer,&line).await
}
pub async fn run()->anyhow::Result<()> {
    fury_platform::process_tree::worker_init()?;
    let mut input=Reader::new(BufReader::new(tokio::io::stdin()),1024*1024);let mut output=tokio::io::stdout();
    let first=input.packet().await?.ok_or_else(||error("script.protocol"))?;
    input.limit=MAX_FRAME;
    let config:Value=serde_json::from_slice(&first).map_err(|_|error("script.protocol"))?;
    let runtime:Runtime=serde_json::from_value(config["runtime"].clone()).map_err(|_|error("script.protocol"))?;
    runtime.verify().await?;
    let mut command=tokio::process::Command::new(&runtime.path);clean_environment(&mut command);
    match runtime.language {
        Language::Javascript=>{command.args(["--input-type=commonjs","-e",include_str!("javascript.cjs")]);},
        Language::Python=>{command.args(["-I","-S","-X","utf8","-u","-c",include_str!("python.py")]);},
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    fury_platform::process_tree::configure(&mut command);
    let mut child=command.spawn().map_err(|_|error("script.runtimeMissing"))?;
    let tree=match fury_platform::process_tree::Tree::attach(child.id().unwrap(),true) {
        Ok(tree)=>tree,Err(_)=>{let _=child.kill().await;return Err(error("script.cleanup"));}
    };
    let mut writer=child.stdin.take().unwrap();let mut stdout=Reader::new(BufReader::new(child.stdout.take().unwrap()),MAX_FRAME);
    let mut stderr=child.stderr.take().unwrap();let mut buffer=[0;4096];
    let result=async {
        // The bootstrap reads nothing except this pipe before evaluating source.
        send(&mut writer,&config["invocation"]).await?;
        let mut total=0;let mut code=None;let mut out_open=true;let mut err_open=true;
        let mut drain=None;
        loop {
            if code.is_some() && !out_open && !err_open {break;}
            tokio::select! {
                message=input.packet()=>match message? {
                    Some(message)=>{write_frame(&mut writer,&message).await?;},
                    None=>return Err(error("wf.cancelled")),
                },
                message=stdout.packet(),if out_open=>match message? {
                    Some(message)=>{total+=message.len();if total>MAX_OUTPUT{return Err(error("script.outputLimit"));}write_frame(&mut output,&message).await?;},
                    None=>out_open=false,
                },
                size=stderr.read(&mut buffer),if err_open=>{
                    let size=size?;if size==0 {err_open=false;}else {
                        total+=size;if total>MAX_OUTPUT{return Err(error("script.outputLimit"));}
                        send(&mut output,&json!({"type":"stderr","text":String::from_utf8_lossy(&buffer[..size])})).await?;
                    }
                },
                status=child.wait(),if code.is_none()=>{
                    code=Some(status?.code().unwrap_or(-1));tree.terminate().map_err(|_|error("script.cleanup"))?;
                    drain=Some(tokio::time::Instant::now()+Duration::from_secs(2));
                },
                _=tokio::time::sleep(Duration::from_millis(100))=>{
                    if drain.is_some_and(|end|tokio::time::Instant::now()>end){return Err(error("script.cleanup"));}
                }
            }
        }
        Ok(code.unwrap_or(-1))
    }.await;
    drop(writer);
    let clean=tree.terminate().is_ok();let _=child.wait().await;drop(tree);
    match result {
        Ok(code) if clean=>send(&mut output,&json!({"type":"worker_exit","code":code,"clean":true})).await,
        result=>{let code=if !clean{"script.cleanup"}else{result.err().and_then(|e|e.downcast_ref::<crate::ipc::Coded>().map(|e|e.code)).unwrap_or("script.failed")};
            send(&mut output,&json!({"type":"worker_exit","code":-1,"error":code,"clean":clean})).await}
    }
}
