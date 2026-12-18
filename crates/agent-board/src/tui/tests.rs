use super::*;
use std::{
    fs::File,
    io::Read,
    mem::MaybeUninit,
    os::{
        fd::FromRawFd,
        unix::process::{CommandExt, ExitStatusExt},
    },
    process::{Child, Command, ExitStatus, Stdio},
    time::Instant,
};

const CHILD: &str = "AGENT_BOARD_TUI_PTY_CHILD";
const ENTER: &[u8] = b"\x1b[?1049h";
const LEAVE: &[u8] = b"\x1b[?1049l";
const DEADLINE: Duration = Duration::from_secs(5);

#[test]
fn terminal_child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let panic_now = Arc::new(AtomicBool::new(false));
    flag::register(libc::SIGUSR1, Arc::clone(&panic_now)).unwrap();
    std::thread::spawn(move || {
        while !panic_now.load(Ordering::Relaxed) {
            std::thread::sleep(POLL);
        }
        panic!("panic from a different thread");
    });
    view(&NeedsYou {
        validated_at: OffsetDateTime::UNIX_EPOCH,
        complete: true,
        items: vec![],
    })
    .unwrap();
}

struct Pty {
    child: Child,
    master: File,
    slave: File,
    original: libc::termios,
}

impl Pty {
    fn start() -> Self {
        let mut master = -1;
        let mut slave = -1;
        let size = libc::winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty writes two owned descriptors on success. The
        // input size lives through the call, null selects default termios.
        let (master, slave) = unsafe {
            assert_eq!(
                libc::openpty(
                    &mut master,
                    &mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    &size
                ),
                0
            );
            (File::from_raw_fd(master), File::from_raw_fd(slave))
        };
        let original = termios(&slave);
        // SAFETY: these operations use the master's live descriptor.
        unsafe {
            assert_eq!(
                libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK),
                0
            );
            assert_eq!(
                libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC),
                0
            );
            assert_eq!(
                libc::fcntl(slave.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC),
                0
            );
        }
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "tui::tests::terminal_child", "--nocapture"])
            .env(CHILD, "1")
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave.try_clone().unwrap()));
        // SAFETY: the post-fork closure only performs tty syscalls using
        // the child's already installed stdin and returns errno on failure.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Self {
            child: command.spawn().unwrap(),
            master,
            slave,
            original,
        }
    }

    fn signal(&self, number: libc::c_int) {
        // SAFETY: the PID is that of our unreaped child.
        assert_eq!(unsafe { libc::kill(self.child.id() as i32, number) }, 0);
    }

    fn expect(&mut self, bytes: &[u8]) {
        let mut got = Vec::new();
        let mut chunk = [0; 4096];
        let until = Instant::now() + DEADLINE;
        loop {
            match self.master.read(&mut chunk) {
                Ok(n) => got.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                Err(e) => panic!("read PTY: {e}"),
            }
            if got.windows(bytes.len()).any(|w| w == bytes) {
                break;
            }
            assert!(
                Instant::now() < until,
                "did not see terminal transition: {got:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn stopped(&self) {
        let until = Instant::now() + DEADLINE;
        let mut status = 0;
        loop {
            // SAFETY: status is writable and the PID is our child.
            let result = unsafe {
                libc::waitpid(
                    self.child.id() as i32,
                    &mut status,
                    libc::WUNTRACED | libc::WNOHANG,
                )
            };
            if result > 0 {
                assert!(libc::WIFSTOPPED(status));
                return;
            }
            assert_eq!(result, 0);
            assert!(Instant::now() < until, "terminal child did not stop");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn exit(&mut self) -> ExitStatus {
        let until = Instant::now() + DEADLINE;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < until, "terminal child did not exit");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn raw(&self) {
        assert_eq!(
            termios(&self.slave).c_lflag & (libc::ECHO | libc::ICANON),
            0
        );
    }

    fn restored(&self) {
        let now = termios(&self.slave);
        assert_eq!(
            (now.c_iflag, now.c_oflag, now.c_cflag, now.c_lflag, now.c_cc),
            (
                self.original.c_iflag,
                self.original.c_oflag,
                self.original.c_cflag,
                self.original.c_lflag,
                self.original.c_cc
            )
        );
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn termios(tty: &File) -> libc::termios {
    let mut value = MaybeUninit::uninit();
    // SAFETY: tcgetattr initializes value on success.
    unsafe {
        assert_eq!(libc::tcgetattr(tty.as_raw_fd(), value.as_mut_ptr()), 0);
        value.assume_init()
    }
}

#[test]
fn pty_restores_terminal_on_signals_and_panic() {
    for signal in [SIGINT, SIGTERM, SIGQUIT, libc::SIGUSR1] {
        let mut pty = Pty::start();
        pty.expect(ENTER);
        pty.raw();
        pty.signal(signal);
        pty.expect(LEAVE);
        let status = pty.exit();
        if signal == libc::SIGUSR1 {
            assert_eq!(status.code(), Some(101));
        } else {
            assert_eq!(status.signal(), Some(signal));
        }
        pty.restored();
    }

    let mut pty = Pty::start();
    pty.expect(ENTER);
    for key in [false, true] {
        if key {
            pty.master.write_all(b"\x1a").unwrap(); // Ctrl-Z in raw mode.
        } else {
            pty.signal(SIGTSTP);
        }
        pty.expect(LEAVE);
        pty.stopped();
        pty.restored();
        pty.signal(libc::SIGCONT);
        pty.expect(ENTER);
        pty.raw();
    }
    pty.master.write_all(b"\x03").unwrap(); // Ctrl-C in raw mode.
    pty.expect(LEAVE);
    assert!(pty.exit().success());
    pty.restored();
}

#[test]
fn display_strips_terminal_controls() {
    assert_eq!(plain("a\x1b[31m\u{009b}\n\rb"), "a[31mb");
}

#[test]
fn question_wraps_on_a_narrow_terminal() {
    let now = OffsetDateTime::UNIX_EPOCH;
    let list = NeedsYou {
        validated_at: now,
        complete: true,
        items: vec![reader::Row {
            item: "example/work#42".into(),
            ask: Some("First part next part".into()),
            waiting_since: now,
        }],
    };
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(14, 8)).unwrap();
    terminal.draw(|frame| draw(frame, &list, 0, now)).unwrap();
    let buffer = terminal.backend().buffer();
    let symbols: Vec<_> = buffer.content.iter().map(|cell| cell.symbol()).collect();
    assert!(
        symbols
            .chunks(14)
            .any(|row| row.concat().contains("next part"))
    );
}

#[test]
fn freshness_is_bounded_in_both_directions() {
    let now = OffsetDateTime::UNIX_EPOCH;
    let second = time::Duration::SECOND;
    assert!(is_fresh(now, now - MAX_PUBLICATION_AGE));
    assert!(!is_fresh(now, now - MAX_PUBLICATION_AGE - second));
    assert!(!is_fresh(now, now + second));
}
