//! Putting a downloaded package in the running app's place.

use std::path::Path;

/// The names a package for this build goes by in the manifest, the most
/// particular first. They are Tauri's, whose updater read the same manifest.
pub fn targets() -> Vec<String> {
    let (os, kind) = if cfg!(target_os = "macos") {
        ("darwin", "app")
    } else if cfg!(windows) {
        ("windows", "nsis")
    } else {
        ("linux", "deb")
    };
    let arch = std::env::consts::ARCH.to_string();
    let arch = if arch == "x86" { "i686".into() } else { arch };
    let plain = format!("{os}-{arch}");
    vec![format!("{plain}-{kind}"), plain]
}

/// Through the system's own prompt for an administrator's password.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn install(package: &[u8], dir: &Path, exe: &Path) -> Result<(), String> {
    // Only the .deb puts it there; anything else is not this package's to
    // replace.
    if !exe.starts_with("/usr") {
        return Err("這一份不是用 .deb 安裝的，請自行更新".into());
    }
    let path = dir.join("trem-lite.deb");
    write(&path, package)?;
    let mut command = std::process::Command::new("pkexec");
    command.args(["dpkg", "-i"]).arg(&path);
    run(&mut command)
}

/// The installer waits for this process to end, replaces the program and
/// starts it again (packaging/windows/installer.nsi), so this never returns
/// once it runs.
#[cfg(windows)]
pub fn install(package: &[u8], dir: &Path, _: &Path) -> Result<(), String> {
    let path = dir.join("trem-lite-setup.exe");
    write(&path, package)?;
    let mut command = std::process::Command::new(&path);
    command.args(["/S", "/R"]);
    command.spawn().map_err(|e| e.to_string())?;
    crate::launch::exit()
}

/// The new bundle is unpacked beside the old one and takes its name; where the
/// user may not write there, macOS asks for an administrator's password.
#[cfg(target_os = "macos")]
pub fn install(package: &[u8], dir: &Path, exe: &Path) -> Result<(), String> {
    use std::process::Command;

    // TREM-Lite.app/Contents/MacOS/trem-lite
    let bundle = exe.ancestors().nth(3);
    let bundle = bundle.filter(|b| b.extension().is_some_and(|e| e == "app"));
    let bundle = bundle.ok_or("這一份不在 .app 裡，請自行更新")?;
    let archive = dir.join("trem-lite.app.tar.gz");
    write(&archive, package)?;
    let unpacked = dir.join("unpacked");
    std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
    let mut tar = Command::new("/usr/bin/tar");
    run(tar.arg("-xzf").arg(&archive).arg("-C").arg(&unpacked))?;
    let mut inside = std::fs::read_dir(&unpacked).map_err(|e| e.to_string())?;
    let new = inside.find_map(|entry| {
        let path = entry.ok()?.path();
        path.extension().is_some_and(|e| e == "app").then_some(path)
    });
    let new = new.ok_or("更新檔裡沒有 .app")?;

    let old = dir.join("old.app");
    let moved = std::fs::rename(bundle, &old).and_then(|()| {
        std::fs::rename(&new, bundle).inspect_err(|_| {
            let _ = std::fs::rename(&old, bundle);
        })
    });
    if moved.is_ok() {
        return Ok(());
    }
    // `quoted form of` puts each path past the shell as one word.
    let script = "on run {old, new}\n\
        do shell script \"rm -rf \" & quoted form of old & \" && mv -f \" & \
        quoted form of new & \" \" & quoted form of old with administrator privileges\n\
        end run";
    run(Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .arg(bundle)
        .arg(&new))
}

fn write(path: &Path, package: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, package).map_err(|e| e.to_string())
}

#[cfg(unix)]
fn run(command: &mut std::process::Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.output().map_err(|e| format!("{name}：{e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(format!("{name} {}：{}", output.status, said.trim()))
}
