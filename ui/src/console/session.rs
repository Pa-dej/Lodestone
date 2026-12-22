use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    sync::FairMutex,
    term::{Config, Term, TermMode},
    tty::{self, Options},
    vte::ansi::{CursorShape, CursorStyle},
};
use std::{
    borrow::Cow,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone)]
pub(super) struct TerminalEvents {
    sender: async_channel::Sender<Event>,
    wake_pending: Arc<AtomicBool>,
    closed: Option<async_channel::Sender<()>>,
}

impl TerminalEvents {
    pub fn channel() -> (Self, async_channel::Receiver<Event>) {
        let (sender, receiver) = async_channel::unbounded();
        (
            Self {
                sender,
                wake_pending: Arc::default(),
                closed: None,
            },
            receiver,
        )
    }

    pub fn acknowledge_wakeup(&self) {
        self.wake_pending.store(false, Ordering::Relaxed);
    }
}

impl EventListener for TerminalEvents {
    fn send_event(&self, event: Event) {
        if matches!(event, Event::ChildExit(_) | Event::Exit) {
            if let Some(signal) = &self.closed {
                let _ = signal.try_send(());
            }
        }
        match event {
            Event::Wakeup if self.wake_pending.swap(true, Ordering::Relaxed) => return,
            Event::Wakeup
            | Event::Title(_)
            | Event::ResetTitle
            | Event::CursorBlinkingChange
            | Event::Exit
            | Event::ChildExit(_)
            | Event::PtyWrite(_)
            | Event::ColorRequest(_, _)
            | Event::TextAreaSizeRequest(_) => {}
            _ => return,
        }
        let _ = self.sender.try_send(event);
    }
}

struct GridDimensions(WindowSize);

impl Dimensions for GridDimensions {
    fn columns(&self) -> usize {
        self.0.num_cols.into()
    }
    fn screen_lines(&self) -> usize {
        self.0.num_lines.into()
    }
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
}

pub(super) struct Session {
    pub terminal: Arc<FairMutex<Term<TerminalEvents>>>,
    sender: EventLoopSender,
    pid: u32,
    size: WindowSize,
}

impl Session {
    pub fn open(
        size: WindowSize,
        events: TerminalEvents,
        cwd: Option<std::path::PathBuf>,
    ) -> io::Result<Self> {
        Self::open_in(size, events, Vec::new(), cwd)
    }

    #[cfg(test)]
    fn open_with_args(
        size: WindowSize,
        events: TerminalEvents,
        args: Vec<String>,
    ) -> io::Result<Self> {
        Self::open_in(size, events, args, None)
    }
    fn open_in(
        size: WindowSize,
        events: TerminalEvents,
        args: Vec<String>,
        cwd: Option<std::path::PathBuf>,
    ) -> io::Result<Self> {
        let options = Options {
            working_directory: cwd,
            shell: cfg!(windows).then(|| {
                let cmd = std::env::var("SystemRoot")
                    .map(|root| format!(r"{root}\System32\cmd.exe"))
                    .unwrap_or_else(|_| "cmd.exe".into());
                tty::Shell::new(cmd, args)
            }),
            drain_on_exit: true,
            env: [
                ("TERM".into(), "xterm-256color".into()),
                ("COLORTERM".into(), "truecolor".into()),
            ]
            .into(),
            ..Options::default()
        };
        Self::spawn(size, events, options)
    }

    fn spawn(size: WindowSize, events: TerminalEvents, options: Options) -> io::Result<Self> {
        let terminal = Arc::new(FairMutex::new(Term::new(
            Config {
                default_cursor_style: CursorStyle {
                    shape: CursorShape::Block,
                    blinking: true,
                },
                ..Config::default()
            },
            &GridDimensions(size),
            events.clone(),
        )));
        let pty = tty::new(&options, size, 0)?;
        #[cfg(windows)]
        let pid = pty.child_watcher().pid().map_or(0, |id| id.get());
        #[cfg(unix)]
        let pid = pty.child().id();
        let event_loop = EventLoop::new(terminal.clone(), events, pty, true, false)?;
        let sender = event_loop.channel();
        event_loop.spawn();
        Ok(Self {
            terminal,
            pid,
            sender,
            size,
        })
    }

    pub fn resize(&mut self, size: WindowSize) {
        if self.size.num_cols == size.num_cols
            && self.size.num_lines == size.num_lines
            && self.size.cell_width == size.cell_width
            && self.size.cell_height == size.cell_height
        {
            return;
        }
        self.size = size;
        self.terminal.lock().resize(GridDimensions(size));
        let _ = self.sender.send(Msg::Resize(size));
    }

    pub fn mode(&self) -> TermMode {
        *self.terminal.lock().mode()
    }

    pub fn send(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let _ = self.sender.send(Msg::Input(bytes.into()));
    }

    pub fn type_text(&self, bytes: Vec<u8>) -> bool {
        let mut term = self.terminal.lock();
        term.selection = None;
        if term.grid().display_offset() != 0 {
            term.scroll_display(Scroll::Bottom);
        }
        drop(term);
        self.sender.send(Msg::Input(bytes.into())).is_ok()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

/// A live PTY created before its tab is first painted.
pub struct ProcessSession {
    pub(super) session: Session,
    pub(super) events: TerminalEvents,
    pub(super) receiver: async_channel::Receiver<Event>,
}

#[derive(Clone)]
pub struct ProcessControl {
    pub pid: u32,
    sender: EventLoopSender,
    terminal: Arc<FairMutex<Term<TerminalEvents>>>,
    closed: async_channel::Receiver<()>,
}

impl ProcessControl {
    pub async fn wait(&self) {
        let _ = self.closed.recv().await;
    }
    pub fn write_line(&self, text: &str) -> io::Result<()> {
        self.sender
            .send(Msg::Input(format!("{text}\r").into_bytes().into()))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "Terminal closed"))
    }
    pub fn screen(&self) -> String {
        self.recent_output(0)
    }
    pub fn recent_output(&self, history: usize) -> String {
        use alacritty_terminal::index::{Column, Line, Point};
        let term = self.terminal.lock();
        term.bounds_to_string(
            Point::new(Line(-(term.history_size().min(history) as i32)), Column(0)),
            Point::new(term.bottommost_line(), term.last_column()),
        )
    }
}

impl ProcessSession {
    pub fn launch(
        cwd: std::path::PathBuf,
        program: String,
        args: Vec<String>,
    ) -> io::Result<(Self, ProcessControl)> {
        let size = WindowSize {
            num_cols: 110,
            num_lines: 30,
            cell_width: 8,
            cell_height: 16,
        };
        let (mut events, receiver) = TerminalEvents::channel();
        let (signal, closed) = async_channel::bounded(1);
        events.closed = Some(signal);
        let mut options = Options {
            working_directory: Some(cwd),
            drain_on_exit: true,
            env: [
                ("TERM".into(), "xterm-256color".into()),
                ("COLORTERM".into(), "truecolor".into()),
            ]
            .into(),
            ..Options::default()
        };
        #[cfg(windows)]
        {
            // Expand each argument once, inside quotes, with delayed expansion disabled.
            let mut words = Vec::new();
            for (index, value) in std::iter::once(program).chain(args).enumerate() {
                if value.contains(['"', '\r', '\n', '\0']) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Invalid quote or newline in command argument",
                    ));
                }
                let key = format!("LODESTONE_ARG_{index}");
                words.push(format!("\"%{key}%\""));
                options.env.insert(key, value);
            }
            let cmd = std::env::var("SystemRoot")
                .map(|r| format!(r"{r}\System32\cmd.exe"))
                .unwrap_or_else(|_| "cmd.exe".into());
            options.escape_args = false;
            options.shell = Some(tty::Shell::new(
                cmd,
                vec![
                    "/d".into(),
                    "/v:off".into(),
                    "/s".into(),
                    "/c".into(),
                    format!("\"{}\"", words.join(" ")),
                ],
            ));
        }
        #[cfg(unix)]
        {
            options.shell = Some(tty::Shell::new(program, args));
        }
        let session = Session::spawn(size, events.clone(), options)?;
        let control = ProcessControl {
            pid: session.pid,
            sender: session.sender.clone(),
            terminal: session.terminal.clone(),
            closed,
        };
        Ok((
            Self {
                session,
                events,
                receiver,
            },
            control,
        ))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use alacritty_terminal::vte::ansi::Rgb;
    use std::{
        thread,
        time::{Duration, Instant},
    };

    fn open() -> (Session, TerminalEvents, async_channel::Receiver<Event>) {
        let (events, receiver) = TerminalEvents::channel();
        // Keep prompt assertions independent of user AutoRun scripts.
        let session = Session::open_with_args(
            WindowSize {
                num_lines: 16,
                num_cols: 90,
                cell_width: 8,
                cell_height: 20,
            },
            events.clone(),
            vec!["/d".into()],
        )
        .unwrap();
        (session, events, receiver)
    }

    fn wait_for(
        session: &Session,
        events: &TerminalEvents,
        receiver: &async_channel::Receiver<Event>,
        text: &str,
        alternate_screen: Option<bool>,
    ) {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            while let Ok(event) = receiver.try_recv() {
                match event {
                    Event::Wakeup => events.acknowledge_wakeup(),
                    Event::PtyWrite(text) => session.send(text.into_bytes()),
                    Event::TextAreaSizeRequest(reply) => {
                        session.send(reply(session.size).into_bytes())
                    }
                    Event::ColorRequest(_, reply) => {
                        session.send(reply(Rgb { r: 0, g: 0, b: 0 }).into_bytes())
                    }
                    _ => {}
                }
            }
            let term = session.terminal.lock();
            let screen: String = term
                .grid()
                .display_iter()
                .map(|indexed| indexed.cell.c)
                .collect();
            if screen.contains(text)
                && alternate_screen
                    .is_none_or(|active| term.mode().contains(TermMode::ALT_SCREEN) == active)
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "Expected {text:?} in the terminal grid with alternate screen {alternate_screen:?}, got {:?}: {screen:?}",
                term.mode()
            );
            drop(term);
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    #[ignore = "build cli-test before running the interactive ConPTY check"]
    fn cli_test_animates_edits_and_returns_to_cmd() {
        let (session, events, receiver) = open();
        wait_for(&session, &events, &receiver, ">", Some(false));
        let exe = std::env::current_exe().unwrap();
        let demo = exe.parent().unwrap().parent().unwrap().join("cli-test.exe");
        assert!(demo.is_file());
        session.send(format!("\"{}\"\r", demo.display()).into_bytes());
        wait_for(&session, &events, &receiver, "CLI-TEST   AUTO", Some(true));
        let first = session.terminal.lock().grid().cursor.point;
        let deadline = Instant::now() + Duration::from_secs(2);
        while session.terminal.lock().grid().cursor.point == first {
            assert!(Instant::now() < deadline, "AUTO cursor did not advance");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(session.terminal.lock().grid().display_iter().any(|entry| {
            matches!(entry.cell.bg, alacritty_terminal::vte::ansi::Color::Spec(_))
        }));
        session.send(&b"ac\x1b[Db"[..]);
        wait_for(&session, &events, &receiver, "> abc", Some(true));
        session.send(&b"\x1bOQ"[..]);
        wait_for(&session, &events, &receiver, "EDIT  /  BEAM", Some(true));
        assert_eq!(
            session.terminal.lock().cursor_style().shape,
            CursorShape::Beam
        );
        session.send(&b"\t"[..]);
        wait_for(&session, &events, &receiver, "CLI-TEST   AUTO", Some(true));
        session.send(&b"\x1b"[..]);
        wait_for(&session, &events, &receiver, ">", Some(false));
    }

    #[test]
    fn cmd_prompt_preserves_ansi_colors_and_reset() {
        use alacritty_terminal::vte::ansi::{Color, NamedColor};
        let (session, events, receiver) = open();
        wait_for(&session, &events, &receiver, ">", Some(false));
        session.send(&b"prompt $E[91;44mX$E[0mY$G\r"[..]);
        wait_for(&session, &events, &receiver, "XY>", Some(false));
        let term = session.terminal.lock();
        assert!(term.cursor_style().blinking);
        let cells: Vec<_> = term.grid().display_iter().map(|entry| entry.cell).collect();
        let prompt = cells
            .windows(3)
            .find(|w| [w[0].c, w[1].c, w[2].c] == ['X', 'Y', '>'])
            .unwrap();
        assert_eq!(prompt[0].fg, Color::Named(NamedColor::BrightRed));
        assert_eq!(prompt[0].bg, Color::Named(NamedColor::Blue));
        assert_eq!(prompt[1].fg, Color::Named(NamedColor::Foreground));
        assert_eq!(prompt[1].bg, Color::Named(NamedColor::Background));
    }

    #[test]
    fn command_prompt_uses_conpty_scrollback_and_resize() {
        let (mut session, events, receiver) = open();
        wait_for(&session, &events, &receiver, ">", Some(false));
        session.send(&b"for /L %i in (1,1,32) do @echo kit-ui-line-%i\r"[..]);
        wait_for(&session, &events, &receiver, "kit-ui-line-32", Some(false));
        assert!(session.terminal.lock().history_size() > 0);
        session.terminal.lock().scroll_display(Scroll::Top);
        wait_for(&session, &events, &receiver, "kit-ui-line-1", Some(false));
        session.resize(WindowSize {
            num_cols: 110,
            num_lines: 22,
            ..session.size
        });
        assert_eq!(session.terminal.lock().columns(), 110);
        assert_eq!(session.terminal.lock().screen_lines(), 22);
    }

    #[test]
    #[ignore = "requires nvim and nano on PATH"]
    fn fullscreen_editors_take_over_the_grid_and_return_to_cmd() {
        let (session, events, receiver) = open();
        wait_for(&session, &events, &receiver, ">", Some(false));
        session.send(&b"nvim --clean -c \"set laststatus=2\"\r"[..]);
        wait_for(&session, &events, &receiver, "[No Name]", Some(true));
        session.send(&b"ikit-ui-nvim\x1b"[..]);
        wait_for(&session, &events, &receiver, "kit-ui-nvim", Some(true));
        session.send(&b":q!\r"[..]);
        wait_for(&session, &events, &receiver, ">", Some(false));
        session.send(&b"set LANG=C&& nano\r"[..]);
        wait_for(&session, &events, &receiver, "GNU nano", None);
        session.send(&b"kit-ui-nano"[..]);
        wait_for(&session, &events, &receiver, "kit-ui-nano", None);
        session.send(&b"\x18"[..]);
        wait_for(&session, &events, &receiver, "Save modified buffer", None);
        session.send(&b"n"[..]);
        wait_for(&session, &events, &receiver, ">", Some(false));
    }
}
