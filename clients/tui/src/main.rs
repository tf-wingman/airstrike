//! A single terminal event loop keeps keyboard input responsive during network
//! operations. Server-side runs continue independently of the client process.

use airstrike_sdk::{Client, DEFAULT_URL, Theme, token_from_env};
use airstrike_tui::{
    app::App,
    theme::{self, Depth},
};
use anyhow::{Result, ensure};
use clap::Parser;
use crossterm::{
    event::{DisableBracketedPaste, EnableBracketedPaste, Event, EventStream, KeyEventKind},
    execute,
};
use futures::StreamExt;
use std::{
    env,
    io::{self, IsTerminal},
    time::Duration,
};
use tokio::{
    task::JoinSet,
    time::{self, MissedTickBehavior},
};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    version,
    about = "Manage Targets, testing and evidence from a terminal.",
    after_help = "Set AIRSTRIKE_TOKEN or AIRSTRIKE_TOKEN_FILE, or sign in at the masked prompt.\nPress ? for help and Space for actions in the current workspace."
)]
struct Args {
    /// Server origin, optionally including a reverse proxy prefix
    #[arg(long, alias="url", env="AIRSTRIKE_URL", hide_env_values=true, default_value=DEFAULT_URL)]
    server: String,
    /// Open a Target after verifying your access
    #[arg(long)]
    target: Option<Uuid>,
    /// Initial theme, e.g. solarized-dark or monokai-light
    #[arg(long)]
    theme: Option<Theme>,
    /// Use monochrome text and symbols
    #[arg(long)]
    no_color: bool,
}

struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), DisableBracketedPaste);
        ratatui::restore();
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args = Args::parse();
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "AirStrike TUI requires an interactive terminal"
    );
    let client = if env::var_os("AIRSTRIKE_TOKEN").is_some()
        || env::var_os("AIRSTRIKE_TOKEN_FILE").is_some()
    {
        Some(Client::new(&args.server, &token_from_env()?)?)
    } else {
        None
    };
    let mut app = App::new(
        args.server,
        client,
        args.target,
        args.theme.unwrap_or_else(theme::load),
        Depth::detect(args.no_color),
    )?;
    let mut terminal = ratatui::try_init()?;
    let _restore = Restore;
    execute!(io::stdout(), EnableBracketedPaste)?;
    let mut events = EventStream::new();
    let mut tick = time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut ticks = 0u64;
    let mut generation = app.work.queue.generation();
    let mut tasks = JoinSet::new();
    while !app.quit {
        if generation != app.work.queue.generation() {
            tasks.abort_all();
            generation = app.work.queue.generation();
        }
        if let Some(client) = &app.client {
            while let Some(request) = app.work.queue.outgoing.pop_front() {
                tasks.spawn(request.execute(client.clone()));
            }
        }
        terminal.draw(|frame| app.render(frame))?;
        tokio::select! {
            input=events.next()=>match input.transpose()? {
                Some(Event::Key(key)) if key.kind != KeyEventKind::Release=>app.key(key),
                Some(Event::Paste(data))=>app.paste(&data),
                Some(_)=>{}
                None=>break,
            },
            result=tasks.join_next(), if !tasks.is_empty()=>match result {
                Some(Ok(reply))=>app.receive(reply),
                Some(Err(error)) if !error.is_cancelled()=>return Err(error.into()),
                _=>{}
            },
            _=tick.tick()=>{
                ticks=ticks.wrapping_add(1);
                app.tick(ticks.is_multiple_of(5));
            }
            _=tokio::signal::ctrl_c()=>break,
        }
    }
    Ok(())
}
