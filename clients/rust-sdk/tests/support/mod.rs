//! One local HTTP exchange per fixture. Capture the exact wire request.
use std::{collections::HashMap, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
    time::timeout,
};

#[derive(Debug)]
pub struct Request {
    pub line: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

pub fn ok(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

pub async fn server<const N: usize>(replies: [String; N]) -> (String, JoinHandle<Vec<Request>>) {
    server_bytes(replies.map(String::into_bytes)).await
}

pub async fn server_bytes<const N: usize>(
    replies: [Vec<u8>; N],
) -> (String, JoinHandle<Vec<Request>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let mut captured = Vec::new();
        for reply in replies {
            let (stream, _) = timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let mut headers = HashMap::new();
            loop {
                let mut field = String::new();
                reader.read_line(&mut field).await.unwrap();
                if field.trim().is_empty() {
                    break;
                }
                let (name, value) = field.split_once(':').unwrap();
                headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
            }
            let size = headers
                .get("content-length")
                .map_or(0, |s| s.parse::<usize>().unwrap());
            let mut body = vec![0; size];
            reader.read_exact(&mut body).await.unwrap();
            captured.push(Request {
                line: line.trim().to_owned(),
                headers,
                body: String::from_utf8(body).unwrap(),
            });
            reader.get_mut().write_all(&reply).await.unwrap();
        }
        captured
    });
    (url, task)
}
