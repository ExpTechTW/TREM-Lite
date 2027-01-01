//! Reads the engine's announcements aloud with the system's Mandarin voice,
//! one after another, on a thread of its own.

use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// How often a voice at work is looked at.
const LOOK: Duration = Duration::from_millis(50);
/// Something may wait for an announcement to be over. Where nothing can be
/// said, it is over after as long as reading it might take.
const UNSPOKEN: Duration = Duration::from_secs(15);

enum Command {
    Say(Line, bool),
    Stop,
}

struct Line {
    text: String,
    token: Option<u64>,
}

pub struct Speech(Sender<Command>);

impl Speech {
    /// `over` is told the token of an announcement said, or cut off.
    pub fn start(over: impl Fn(u64) + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new()
            .name("trem-speech".into())
            .spawn(move || run(&rx, over));
        Self(tx)
    }

    /// After what is being said, or in its place.
    pub fn say(&self, text: String, interrupt: bool, token: Option<u64>) {
        let _ = self.0.send(Command::Say(Line { text, token }, interrupt));
    }

    /// Drops what is being said, and what is to come.
    pub fn stop(&self) {
        let _ = self.0.send(Command::Stop);
    }
}

enum Saying {
    Aloud(voice::Utterance),
    /// Nothing to hear until then.
    Unspoken(Instant),
}

fn run(commands: &Receiver<Command>, over: impl Fn(u64)) {
    let mut voice = None;
    let mut queue = VecDeque::<Line>::new();
    let mut now: Option<(Saying, Option<u64>)> = None;
    loop {
        let command = match now {
            Some(_) => commands.recv_timeout(LOOK),
            None => commands.recv().map_err(RecvTimeoutError::from),
        };
        let cut = match &command {
            Ok(Command::Say(_, interrupt)) => *interrupt,
            Ok(Command::Stop) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if cut {
            if let Some((saying, token)) = now.take() {
                if let Saying::Aloud(utterance) = saying {
                    utterance.stop();
                }
                token.into_iter().for_each(&over);
            }
            queue.drain(..).filter_map(|l| l.token).for_each(&over);
        }
        if let Ok(Command::Say(line, _)) = command {
            queue.push_back(line);
        }

        if let Some((saying, token)) = &mut now {
            let done = match saying {
                Saying::Aloud(utterance) => utterance.done(),
                Saying::Unspoken(until) => Instant::now() >= *until,
            };
            if done {
                token.take().into_iter().for_each(&over);
                now = None;
            }
        }
        while now.is_none() {
            let Some(line) = queue.pop_front() else { break };
            let saying = match voice::say(&mut voice, &line.text) {
                Ok(utterance) => Saying::Aloud(utterance),
                Err(e) => {
                    log::warn!(target: "speech", "語音失敗（{e}）：{}", line.text);
                    if line.token.is_none() {
                        continue;
                    }
                    Saying::Unspoken(Instant::now() + UNSPOKEN)
                }
            };
            now = Some((saying, line.token));
        }
    }
}

/// The system's own program for it: `say` on macOS, and elsewhere
/// speech-dispatcher's client, which desktops with a screen reader have.
#[cfg(not(windows))]
mod voice {
    use std::process::{Child, Command, Stdio};

    pub struct Utterance(Child);

    fn quietly(program: &str) -> Command {
        let mut command = Command::new(program);
        command.stdin(Stdio::null());
        command.stdout(Stdio::null()).stderr(Stdio::null());
        command
    }

    #[cfg(target_os = "macos")]
    pub fn say(voice: &mut Option<Option<String>>, text: &str) -> Result<Utterance, String> {
        // `Meijia (Premium)    zh_TW    # 您好…`: the first Taiwanese one.
        let voice = voice.get_or_insert_with(|| {
            let list = Command::new("say").args(["-v", "?"]).output().ok()?;
            let list = String::from_utf8_lossy(&list.stdout);
            let line = list.lines().find(|l| l.contains("zh_TW"))?;
            Some(line.split("zh_TW").next()?.trim().to_string())
        });
        let mut command = quietly("say");
        if let Some(voice) = voice {
            command.args(["-v", voice]);
        }
        let child = command.arg(text).spawn();
        child.map(Utterance).map_err(|e| e.to_string())
    }

    #[cfg(not(target_os = "macos"))]
    pub fn say(_: &mut Option<()>, text: &str) -> Result<Utterance, String> {
        let mut command = quietly("spd-say");
        command.args(["--wait", "--language", "zh-TW", "--", text]);
        let child = command.spawn();
        child.map(Utterance).map_err(|e| format!("spd-say：{e}"))
    }

    impl Utterance {
        pub fn done(&mut self) -> bool {
            !matches!(self.0.try_wait(), Ok(None))
        }

        pub fn stop(mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
            // The voice is the daemon's, and goes on without its client.
            #[cfg(not(target_os = "macos"))]
            let _ = quietly("spd-say").arg("--stop").status();
        }
    }
}

/// SAPI, which every Windows has, with a Taiwanese voice if there is one.
#[cfg(windows)]
mod voice {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Media::Speech::{
        ISpObjectTokenCategory, ISpVoice, SpObjectTokenCategory, SpVoice, SPCAT_VOICES, SPF_ASYNC,
        SPF_PURGEBEFORESPEAK, SPVOICESTATUS,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    pub struct Utterance(ISpVoice);

    fn open() -> windows::core::Result<ISpVoice> {
        // SAFETY: COM, on the one thread that uses the voice; every pointer
        // given is to a value alive for its call.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)?;
            let category: ISpObjectTokenCategory =
                CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
            category.SetId(SPCAT_VOICES, false)?;
            // 404 is the language's number, in hexadecimal.
            let voices = category.EnumTokens(w!("Language=404"), PCWSTR::null())?;
            let mut first = None;
            let _ = voices.Next(1, &mut first, None);
            if let Some(token) = first {
                voice.SetVoice(&token)?;
            }
            Ok(voice)
        }
    }

    pub fn say(voice: &mut Option<ISpVoice>, text: &str) -> Result<Utterance, String> {
        let voice = match voice {
            Some(voice) => voice,
            None => voice.insert(open().map_err(|e| e.to_string())?),
        };
        let flags = SPF_ASYNC.0 as u32;
        // SAFETY: SAPI copies the text before it returns.
        unsafe { voice.Speak(&HSTRING::from(text), flags, None) }.map_err(|e| e.to_string())?;
        Ok(Utterance(voice.clone()))
    }

    impl Utterance {
        pub fn done(&mut self) -> bool {
            let mut status = SPVOICESTATUS::default();
            // SAFETY: `status` is alive for the call, and no bookmark is asked for.
            let asked = unsafe { self.0.GetStatus(&mut status, std::ptr::null_mut()) };
            const DONE: u32 = 1;
            asked.is_err() || status.dwRunningState == DONE
        }

        pub fn stop(self) {
            let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32;
            // SAFETY: as for `Speak` above, with nothing to say.
            let _ = unsafe { self.0.Speak(PCWSTR::null(), flags, None) };
        }
    }
}
