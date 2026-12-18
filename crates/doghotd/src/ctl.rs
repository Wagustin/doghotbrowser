use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;

pub fn run(args: &[String]) -> Result<(), String> {
    if args.first().map(String::as_str) == Some("help") || args.is_empty() {
        println!("doghot ctl <view|move|click|drag|scroll|type|key|wait|navigate|tabs|rest> [JSON arguments]");
        return Ok(());
    }
    let name = &args[0];
    let arguments = args
        .get(1)
        .map(|s| serde_json::from_str(s).map_err(|e| e.to_string()))
        .transpose()?
        .unwrap_or_else(|| json!({}));
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}});
    let mut stream = TcpStream::connect("127.0.0.1:7300").map_err(|e| e.to_string())?;
    let body = request.to_string();
    write!(stream, "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).map_err(|e| e.to_string())?;
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .map_err(|e| e.to_string())?;
    let payload = response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .unwrap_or("");
    let value: Value = serde_json::from_str(payload).map_err(|e| e.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
    );
    Ok(())
}
