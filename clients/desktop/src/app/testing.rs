//! Headless native controls and exact requests against a disposable HTTP listener.
use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

pub(crate) fn click(ctx: &Context, label: &str, draw: impl FnMut(&mut Ui)) {
    clicks(ctx, label, 1, draw)
}

pub(crate) fn clicks(ctx: &Context, label: &str, count: usize, mut draw: impl FnMut(&mut Ui)) {
    let mut frame = |events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            &mut draw,
        );
        out.textures_delta.clear();
        out
    };
    let pos = frame(vec![])
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() / 2.),
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing button {label}"));
    for index in 0..count {
        if index > 0 {
            frame(vec![]);
        }
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
    }
}

pub(super) async fn exchange(
    app: &mut Session,
    listener: &TcpListener,
    request: &str,
    post: Option<serde_json::Value>,
    response: &impl serde::Serialize,
) {
    tokio::time::timeout(Duration::from_secs(5), async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut data = Vec::new();
        while !data.ends_with(b"\r\n\r\n") {
            data.push(socket.read_u8().await.unwrap());
        }
        let header = String::from_utf8(data).unwrap();
        assert_eq!(header.lines().next().unwrap(), format!("{request} HTTP/1.1"));
        if let Some(post) = post {
            let lower = header.to_ascii_lowercase();
            let size = lower.lines().find_map(|s| s.strip_prefix("content-length: ")).unwrap();
            let mut body = vec![0; size.parse().unwrap()];
            socket.read_exact(&mut body).await.unwrap();
            assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap(), post);
        }
        let body = serde_json::to_string(response).unwrap();
        let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
        socket.write_all(response.as_bytes()).await.unwrap();
        loop {
            if let Some(reply) = app.net.poll() {
                reply.result.unwrap()(app);
                return;
            }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
}
