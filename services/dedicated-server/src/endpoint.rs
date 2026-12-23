//! Headless loopback endpoint discovery and detached administration.
//! No rendering, asset export, window creation or viewer process spawning.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{fs, io::Write, net::SocketAddr, path::Path, time::Duration};

#[derive(Deserialize)]
struct Connection {
    address: SocketAddr,
    instance: u64,
    token: String,
}

/// Only publish identity and the bound address. The caller retains the token.
/// A unique temporary file and rename prevent readers seeing a partial record.
pub fn publish(path: &Path, address: SocketAddr, instance: u64) -> Result<()> {
    ensure!(address.ip().is_loopback() && address.port() != 0 && instance != 0,
        "invalid private endpoint");
    ensure!(!path.exists(), "endpoint record must be fresh");
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    serde_json::to_writer(&mut f, &serde_json::json!({"address":address,"instance":instance}))?;
    f.flush()?;
    drop(f);
    fs::rename(temporary, path)?;
    Ok(())
}

fn read_connection(directory: &Path) -> Result<Connection> {
    let p = directory.join("local-connection.json");
    let c: Connection = if p.exists() {
        ensure!(fs::metadata(&p)?.len() <= 64 * 1024, "connection record too large");
        serde_json::from_reader(fs::File::open(p)?)?
    } else {
        // Client may have closed just after spawning the host. The host
        // publishes only endpoint identity; the client holds its capability.
        let endpoint=directory.join("endpoint.json");
        let token=directory.join("client-token");
        ensure!(fs::metadata(&endpoint)?.len() <= 4096 && fs::metadata(&token)?.len() <= 128,
            "invalid startup connection record");
        let mut value: serde_json::Value = serde_json::from_reader(fs::File::open(endpoint)?)?;
        value["token"] = serde_json::Value::String(fs::read_to_string(token)?);
        serde_json::from_value(value)?
    };
    ensure!(c.address.ip().is_loopback() && c.address.port()!=0
        && vera20k_util::util::watch_local::valid_token(&c.token), "invalid local connection");
    Ok(c)
}

pub fn admin(directory: &Path, action: &str) -> Result<()> {
    use vera20k_util::util::watch_local::{self, AdminAction, Command, Request, MAX_REQUEST, MAX_RESPONSE};
    let action=match action {
        "pause"=>AdminAction::Pause, "resume"=>AdminAction::Resume,
        "save"=>AdminAction::Save, "checkpoint"=>AdminAction::Checkpoint, "stop"=>AdminAction::Stop,
        _=>anyhow::bail!("admin expects pause/resume/save/checkpoint/stop"),
    };
    let c=read_connection(directory)?;
    let mut socket=std::net::TcpStream::connect_timeout(&c.address,Duration::from_secs(3))?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    watch_local::write(&mut socket,&Request{token:c.token.clone(),instance:c.instance,command:Command::Snapshot},MAX_REQUEST)?;
    let snapshot:serde_json::Value=watch_local::read(&mut socket,MAX_RESPONSE)?;
    ensure!(snapshot["kind"]=="snapshot" && snapshot["body"]["instance"].as_u64()==Some(c.instance),
        "instance is not ready or identity differs");
    let generation=snapshot["body"]["generation"].as_u64().context("missing generation")?;
    watch_local::write(&mut socket,&Request{token:c.token,instance:c.instance,
        command:Command::Admin{generation,action}},MAX_REQUEST)?;
    let receipt:serde_json::Value=watch_local::read(&mut socket,MAX_RESPONSE)?;
    ensure!(receipt["kind"]=="admin_ok","admin request refused: {}",receipt["message"]);
    println!("{}",receipt);
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_discovery_is_headless_and_keeps_capability_separate() -> Result<()> {
        let directory = std::env::temp_dir().join(format!("vera-endpoint-{}", crate::new_instance_id()?));
        fs::create_dir(&directory)?;
        let result = (|| -> Result<()> {
            let path=directory.join("endpoint.json");
            let address="127.0.0.1:32199".parse()?;
            assert!(publish(&path,"0.0.0.0:32199".parse()?,1).is_err());
            assert!(publish(&path,"127.0.0.1:0".parse()?,1).is_err());
            publish(&path,address,1)?;
            let data:serde_json::Value=serde_json::from_reader(fs::File::open(&path)?)?;
            assert_eq!(data["address"],"127.0.0.1:32199");
            assert_eq!(data["instance"],1);
            assert_eq!(data.as_object().unwrap().len(),2);
            assert!(publish(&path,address,2).is_err());
            fs::write(directory.join("client-token"),"local_test_token_123456789")?;
            let c=read_connection(&directory)?;
            assert_eq!(c.address,address);
            assert_eq!(c.instance,1);
            assert_eq!(c.token,"local_test_token_123456789");
            Ok(())
        })();
        let _ = fs::remove_dir_all(directory);
        result
    }
}
