//! The local, read-only view of one pass publication.

use crate::{Cli, credentials};
use anyhow::{Context, Result, ensure};
use board_forge::github::DEFAULT_HOST;
use board_forge::pass::holds::reader::{self, NeedsYou};
use crossterm::{
    cursor::Show,
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    widgets::{Block, Paragraph, Wrap},
};
use signal_hook::{
    consts::signal::{SIGINT, SIGQUIT, SIGSTOP, SIGTERM, SIGTSTP},
    flag, low_level,
};
use std::{
    io::{self, IsTerminal, Write},
    os::fd::AsRawFd,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use time::OffsetDateTime;

const PUBLICATION: &str = "cgwalters-forge/bot-ops#1";
const PUBLISHER: &str = "cgwalters-bot";
const POLL: Duration = Duration::from_millis(50);
// The pass revalidates an unchanged publication hourly and runs every ten minutes.
const MAX_PUBLICATION_AGE: time::Duration = time::Duration::minutes(70);

pub(crate) fn run(cli: &Cli) -> Result<()> {
    ensure!(cli.hostname == DEFAULT_HOST, "tui reads only github.com");
    ensure!(
        cli.snapshot.is_none()
            && cli.json.is_none()
            && cli.repo.is_none()
            && cli.board_config.is_none()
            && cli.owner.is_none()
            && cli.project.is_none()
            && cli.policy.is_none(),
        "tui does not accept board selection, snapshot or output options"
    );
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal() && foreground(),
        "tui requires a foreground terminal"
    );
    // Finish credential lookup and the only network read before changing tty
    // modes. Neither a slow read nor its diagnostic can interrupt the UI.
    let client = credentials::github(credentials::Fallback::Gh)?;
    let list = reader::load(&client, PUBLICATION, PUBLISHER)?;
    view(&list)
}

fn foreground() -> bool {
    // SAFETY: these calls only inspect the open stdio fds and this process.
    unsafe {
        let group = libc::getpgrp();
        libc::tcgetpgrp(io::stdin().as_raw_fd()) == group
            && libc::tcgetpgrp(io::stdout().as_raw_fd()) == group
    }
}

// All transitions and panic cleanup hold stdout's reentrant lock. If another
// thread panics, it cannot restore the tty in the middle of entering it; it
// keeps the lock until exit so no frame can be written after restoration.
static ACTIVE: AtomicBool = AtomicBool::new(false);

struct Mode;

impl Mode {
    fn enter(&self) -> Result<()> {
        let mut output = io::stdout().lock();
        ACTIVE.store(true, Ordering::Relaxed);
        enable_raw_mode().context("enable terminal raw mode")?;
        execute!(output, EnterAlternateScreen).context("enter alternate screen")
    }

    fn leave(output: &mut impl Write) -> io::Result<()> {
        if !ACTIVE.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let raw = disable_raw_mode();
        let screen = execute!(output, Show, LeaveAlternateScreen);
        raw.and(screen)
    }
}

impl Drop for Mode {
    fn drop(&mut self) {
        let _ = Self::leave(&mut io::stdout().lock());
    }
}

fn view(list: &NeedsYou) -> Result<()> {
    let signal = Arc::new(AtomicUsize::new(0));
    let suspend = Arc::new(AtomicBool::new(false));
    for number in [SIGINT, SIGTERM, SIGQUIT] {
        flag::register_usize(number, Arc::clone(&signal), number as usize)?;
    }
    flag::register(SIGTSTP, Arc::clone(&suspend))?;
    // This command owns the terminal and runs once per process. Don't print
    // arbitrary panic payloads (possibly from another thread) into the tty.
    std::panic::set_hook(Box::new(|_| {
        let mut output = io::stdout().lock();
        let _ = Mode::leave(&mut output);
        let _ = writeln!(io::stderr(), "agent-board tui panicked");
        std::process::exit(101);
    }));
    session(list, &signal, &suspend)
}

fn session(list: &NeedsYou, signal: &AtomicUsize, suspend: &AtomicBool) -> Result<()> {
    let mode = Mode;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut active = false;
    let mut offset = 0usize;
    let mut redraw = true;
    let mut drawn_at = Instant::now();
    loop {
        let caught = signal.load(Ordering::Relaxed);
        if caught != 0 {
            Mode::leave(&mut io::stdout().lock()).context("restore terminal")?;
            low_level::emulate_default_handler(caught as i32)?;
            return Ok(());
        }
        if suspend.swap(false, Ordering::Relaxed) {
            Mode::leave(&mut io::stdout().lock()).context("restore terminal before suspending")?;
            active = false;
            // SAFETY: the UI thread stops its own process only, after cleanup.
            // SIGSTOP also works in orphaned process groups. The call returns
            // on SIGCONT; don't touch the tty again until foregrounded.
            ensure!(
                unsafe { libc::raise(SIGSTOP) } == 0,
                "could not suspend tui"
            );
            continue;
        }
        if !active {
            if !foreground() {
                std::thread::sleep(POLL);
                continue;
            }
            mode.enter()?;
            terminal.clear()?;
            active = true;
            redraw = true;
        }
        if redraw || drawn_at.elapsed() >= Duration::from_secs(1) {
            terminal
                .draw(|frame| draw(frame, list, offset, OffsetDateTime::now_utc()))
                .context("draw Needs you")?;
            redraw = false;
            drawn_at = Instant::now();
        }
        if !event::poll(POLL)? {
            continue;
        }
        match event::read()? {
            Event::Resize(_, _) => redraw = true,
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                match (key.code, key.modifiers.contains(KeyModifiers::CONTROL)) {
                    (KeyCode::Char('q') | KeyCode::Esc, _) | (KeyCode::Char('c'), true) => {
                        return Mode::leave(&mut io::stdout().lock()).context("restore terminal");
                    }
                    (KeyCode::Char('z'), true) => suspend.store(true, Ordering::Relaxed),
                    (KeyCode::Up, _) => offset = offset.saturating_sub(1),
                    (KeyCode::Down, _) => {
                        offset = (offset + 1).min(list.items.len().saturating_sub(1))
                    }
                    _ => continue,
                }
                redraw = true;
            }
            _ => {}
        }
    }
}

fn draw(frame: &mut Frame<'_>, list: &NeedsYou, offset: usize, now: OffsetDateTime) {
    let area = frame.area();
    let coverage = if list.complete { "" } else { " (partial)" };
    let fresh = is_fresh(now, list.validated_at);
    let status = if list.validated_at > now {
        "clock ahead".to_owned()
    } else {
        let stale = if fresh { "" } else { "stale · " };
        format!("{stale}checked {} ago", age(now, list.validated_at))
    };
    let block = Block::bordered()
        .title(format!("Needs you{coverage} · {status}"))
        .title_bottom(" ↑/↓ scroll · q quit ");
    let text = if list.items.is_empty() {
        if list.complete && fresh {
            "Nothing is waiting"
        } else {
            "No rows; more may be waiting"
        }
        .to_owned()
    } else {
        list.items
            .iter()
            .skip(offset)
            .take(block.inner(area).height.into())
            .map(|row| {
                format!(
                    "{}  {}\n{}",
                    plain(&row.item),
                    age(now, row.waiting_since),
                    plain(row.ask.as_deref().unwrap_or("Detail not published"))
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: true }).block(block),
        area,
    );
}

fn is_fresh(now: OffsetDateTime, validated_at: OffsetDateTime) -> bool {
    (time::Duration::ZERO..=MAX_PUBLICATION_AGE).contains(&(now - validated_at))
}

fn plain(text: &str) -> String {
    // Terminal controls are not display text, even inside a trusted bot's
    // snapshot: the bot quotes issue text written by other people.
    text.chars().filter(|c| !c.is_control()).collect()
}

fn age(now: OffsetDateTime, since: OffsetDateTime) -> String {
    let minutes = (now - since).whole_minutes().max(0);
    match minutes {
        0..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
