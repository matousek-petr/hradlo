//! New versions of the program from its releases on GitHub. The start screen asks for the
//! last one and offers to install it; nowhere else, so that no train can be moving.
//!
//! The package is downloaded by curl, which every system has, so the program needs no
//! encryption of its own. It is used only if it matches the checksum known to GitHub, and
//! the old version is put back if the new one does not start.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{lang, tr};

/// For the user: what is new and packages for all systems.
pub const PAGE: &str = "https://github.com/hradlo-app/hradlo/releases/latest";
const LATEST: &str = "https://api.github.com/repos/hradlo-app/hradlo/releases/latest";
const HISTORY: &str = "https://api.github.com/repos/hradlo-app/hradlo/releases?per_page=20";
const PACKAGES: &str = "https://github.com/hradlo-app/hradlo/releases/download/";

/// The package of this system among those of a release, see `tools/build_*.sh`.
pub const PACKAGE: Option<&str> = if cfg!(target_os = "macos") {
    Some("Hradlo.dmg")
} else if cfg!(all(windows, target_arch = "x86_64")) {
    Some("Hradlo-Setup.exe")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("hradlo-linux-x86_64.tar.gz")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("hradlo-linux-aarch64.tar.gz")
} else {
    None
};
/// Next to what is being replaced, because a file is moved safely only within one disk.
const WORK: &str = ".hradlo-update";
const LARGEST: u64 = 300 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    package: Option<Package>,
    /// What it brings, and what the versions before it do that the user has skipped.
    pub news: Vec<News>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub version: String,
    description: String,
}

impl News {
    /// "heading", "item" or "text" and what it says, in the present language of the program.
    pub fn lines(&self) -> Vec<(&'static str, String)> {
        news(&self.description, lang::get().id())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Package {
    address: String,
    size: u64,
    sha256: String,
}

pub struct Updates {
    /// Address of the description of the last release.
    pub latest: String,
    /// Address of the descriptions of the last releases.
    pub history: String,
    /// Address that leads to the page of the last release.
    pub page: String,
    /// Packages from elsewhere are refused.
    pub packages: String,
    /// The running version and its file.
    pub version: String,
    pub program: PathBuf,
}

/// Where a description of a release stops telling what is new, see `release_notes`.
const DOWNLOADS: &str = "## What to download";

/// Lines of a description of a release without the marks of Markdown. It is in English, the
/// other languages are hidden in comments at its end: `<!-- cs`, the text and `-->`.
fn news(description: &str, language: &str) -> Vec<(&'static str, String)> {
    let all = description.replace("\r\n", "\n");
    let own = all.split_once(&format!("<!-- {language}\n"));
    let own = own.and_then(|(_, text)| Some(text.split_once("-->")?.0));
    let english = all.split("<!--").next().unwrap_or("");
    let text = own.unwrap_or(english).split(DOWNLOADS).next().unwrap_or("");
    let line = |line: &str| {
        let (kind, text) = match line.trim() {
            l if l.starts_with('#') => ("heading", l.trim_start_matches('#')),
            l => l.strip_prefix("- ").map_or(("text", l), |l| ("item", l)),
        };
        let text = text.replace("**", "").replace('`', "");
        // of a link only its text
        let mut parts = text.split("](");
        let mut plain = parts.next().unwrap_or("").replacen('[', "", 1);
        for p in parts {
            plain += &p.split_once(')').map_or(p, |x| x.1).replacen('[', "", 1);
        }
        let plain: String = plain.trim().chars().take(600).collect();
        (!plain.is_empty()).then_some((kind, plain))
    };
    text.lines().filter_map(line).take(60).collect()
}

/// 0.10.0 is newer than 0.9.1. Anything else than three numbers is not a version.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = version
        .split('.')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}

fn newer(version: &str, than: &str) -> bool {
    matches!((numbers(version), numbers(than)), (Some(a), Some(b)) if a > b)
}

fn failed(what: String, why: impl std::fmt::Display) -> String {
    format!("{what}: {why}")
}

fn interrupted() -> String {
    tr!("it was interrupted", "přerušeno", "es wurde abgebrochen")
}

/// A program of the system. It must not flash a black window in Windows.
fn tool(program: impl AsRef<Path>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program.as_ref());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// By their full names, so that nothing else can stand in for them.
fn curl() -> Command {
    let mut c = if cfg!(target_os = "macos") {
        tool("/usr/bin/curl")
    } else if cfg!(windows) {
        let system = std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into());
        tool(Path::new(&system).join("System32").join("curl.exe"))
    } else {
        tool("curl")
    };
    // settings of the user must not change what it does, so this one has to be the first
    c.arg("--disable");
    c.args(["--fail", "--silent", "--show-error", "--location"]);
    c.args(["--user-agent", "Hradlo", "--connect-timeout", "10"]);
    c
}

/// Waits for the program and returns what it has written. `step` is called meanwhile.
fn finish(
    mut child: Child,
    limit: Duration,
    stop: &AtomicBool,
    step: &dyn Fn(),
) -> Result<String, String> {
    let end = Instant::now() + limit;
    // both are read all the time, otherwise a long text would block the program
    fn reader(from: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(f) = from {
                let _ = f.take(4 << 20).read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    }
    let (out, errors) = (reader(child.stdout.take()), reader(child.stderr.take()));
    let problem = loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => break None,
            Ok(Some(s)) => break Some(s.to_string()),
            Err(e) => break Some(e.to_string()),
            Ok(None) if stop.load(Ordering::SeqCst) => break Some(interrupted()),
            Ok(None) if Instant::now() > end => {
                break Some(tr!(
                    "it takes too long",
                    "trvá to moc dlouho",
                    "es dauert zu lange"
                ))
            }
            Ok(None) => {}
        }
        step();
        thread::sleep(Duration::from_millis(100));
    };
    if let Some(p) = problem {
        let _ = child.kill();
        let _ = child.wait();
        let said = errors.join().unwrap_or_default();
        return Err(match said.trim().lines().last() {
            Some(line) => line.into(),
            None => p,
        });
    }
    Ok(out.join().unwrap_or_default())
}

fn run(command: &mut Command, stop: &AtomicBool) -> Result<String, String> {
    let c = command.stdin(Stdio::null()).stdout(Stdio::piped());
    let child = c.stderr(Stdio::piped()).spawn();
    let child = child.map_err(|e| failed(c.get_program().to_string_lossy().into(), e))?;
    finish(child, Duration::from_secs(60), stop, &|| {})
}

impl Updates {
    /// Those of the running program.
    pub fn of_program() -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        #[allow(unused_mut)]
        let mut u = Updates {
            latest: LATEST.into(),
            history: HISTORY.into(),
            page: PAGE.into(),
            packages: PACKAGES.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            program: program.canonicalize().unwrap_or(program),
        };
        // for trials: an address where an imitation of GitHub runs
        #[cfg(debug_assertions)]
        if let Ok(address) = std::env::var("HRADLO_TRIAL_RELEASES") {
            u.latest = format!("{address}latest");
            u.history = format!("{address}history");
            u.page = format!("{address}page");
            u.packages = address;
            u.version = "0.0.1".into();
        }
        Some(u)
    }

    fn curl(&self) -> Command {
        let mut c = curl();
        // the tests have their own server
        let tests = self.latest.starts_with("http://127.0.0.1:");
        let allowed = if tests { "=http" } else { "=https" };
        c.args(["--proto", allowed, "--proto-redir", allowed]);
        c
    }

    /// A version newer than the running one.
    pub fn check(&self) -> Result<Option<Release>, String> {
        let mut release = self.described().or_else(|e| self.named().ok_or(e))?;
        if !newer(&release.version, &self.version) {
            return Ok(None);
        }
        // without them at least the last one stays
        if let Some(news) = self.skipped(&release.version) {
            release.news = news;
        }
        Ok(Some(release))
    }

    fn ask(&self, address: &str) -> Result<Value, String> {
        let mut c = self.curl();
        c.args(["--max-time", "30"]).arg(address);
        let text = run(&mut c, &AtomicBool::new(false))?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    /// News of all versions since the running one, the last one first.
    fn skipped(&self, last: &str) -> Option<Vec<News>> {
        let all = self.ask(&self.history).ok()?;
        let mut all: Vec<News> = all.as_array()?.iter().map(described_news).collect();
        all.retain(|n| {
            newer(&n.version, &self.version) && !newer(&n.version, last) && !n.lines().is_empty()
        });
        all.sort_by_key(|n| std::cmp::Reverse(numbers(&n.version)));
        (!all.is_empty()).then_some(all)
    }

    fn described(&self) -> Result<Release, String> {
        let r = self.ask(&self.latest)?;
        let news = described_news(&r);
        let files = r["assets"].as_array().map_or(&[][..], |a| a);
        let package = files.iter().find(|f| f["name"].as_str() == PACKAGE);
        Ok(Release {
            version: news.version.clone(),
            package: package.and_then(|f| self.package(f)),
            news: [news]
                .into_iter()
                .filter(|n| !n.lines().is_empty())
                .collect(),
        })
    }

    /// Only the version, from the address of its page. GitHub describes releases just 60 times
    /// an hour to one address of the network, which others may have used up; the page has no
    /// such limit. There is no checksum, so the user has to install that version.
    fn named(&self) -> Option<Release> {
        let mut c = self.curl();
        c.args(["--max-time", "30", "--head"]);
        c.args(["--write-out", "\n%{url_effective}"])
            .arg(&self.page);
        let text = run(&mut c, &AtomicBool::new(false)).ok()?;
        let (_, version) = text.lines().last()?.rsplit_once("/tag/v")?;
        numbers(version)?;
        Some(Release {
            version: version.into(),
            package: None,
            news: vec![],
        })
    }

    /// None = something is missing, so the user has to install it.
    fn package(&self, file: &Value) -> Option<Package> {
        let text = |key: &str| Some(file[key].as_str()?.to_string());
        let sha256 = text("digest")?.strip_prefix("sha256:")?.to_lowercase();
        let hexadecimal = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        let p = Package {
            address: text("browser_download_url")?,
            size: file["size"].as_u64()?,
            sha256,
        };
        let right = p.address.starts_with(&self.packages) && (1..LARGEST).contains(&p.size);
        (hexadecimal && right).then_some(p)
    }

    /// What a new version replaces: the application bundle or the folder of the program.
    /// None = built from the source, from a package of the system or without permission.
    fn place(&self) -> Option<PathBuf> {
        let folder = self.program.parent()?;
        if cfg!(target_os = "macos") {
            let bundle = folder.parent()?.parent()?;
            let is_bundle = bundle.extension().is_some_and(|e| e == "app");
            return (is_bundle && writable(bundle.parent()?)).then(|| bundle.into());
        }
        let (mark, work) = if cfg!(windows) {
            // made by the installer
            ("unins000.exe", folder.parent()?)
        } else {
            ("decoders/definitions.bin", folder)
        };
        (folder.join(mark).is_file() && writable(work)).then(|| folder.into())
    }

    /// Whether `install` makes sense, otherwise the user gets only the page.
    pub fn can_install(&self, release: &Release) -> bool {
        release.package.is_some() && self.place().is_some()
    }

    /// Removes what an interrupted installation has left.
    pub fn clean(&self) {
        if let Some(place) = self.place() {
            let _ = fs::remove_dir_all(work_folder(&place));
        }
    }

    /// Downloads and installs the version, `progress` gets percent of the download.
    /// Returns the command that starts it once this program has ended.
    pub fn install(
        &self,
        release: &Release,
        stop: &AtomicBool,
        progress: &dyn Fn(u64),
    ) -> Result<Command, String> {
        let page = || {
            tr!(
                "this copy can not be replaced, download the new version from {PAGE}",
                "tuhle kopii nejde nahradit, novou verzi stáhněte z {PAGE}", "diese Kopie kann nicht ersetzt werden, laden Sie die neue Version von {PAGE} herunter"
            )
        };
        let package = release.package.as_ref().ok_or_else(page)?;
        let place = self.place().ok_or_else(page)?;
        let work = work_folder(&place);
        let _ = fs::remove_dir_all(&work);
        fs::create_dir_all(&work).map_err(|e| {
            failed(
                tr!(
                    "it can not be saved",
                    "nejde uložit",
                    "Speichern nicht möglich"
                ),
                e,
            )
        })?;
        let result = self
            .download(package, &work, stop, progress)
            .and_then(|file| self.replace(&file, &work, &place, &release.version, stop));
        // the installer for Windows is still needed there
        if result.is_err() || !cfg!(windows) {
            let _ = fs::remove_dir_all(&work);
        }
        result
    }

    fn download(
        &self,
        package: &Package,
        work: &Path,
        stop: &AtomicBool,
        progress: &dyn Fn(u64),
    ) -> Result<PathBuf, String> {
        let file = work.join(PACKAGE.unwrap_or("package"));
        let not_downloaded = |why: String| {
            failed(
                tr!(
                    "the new version can not be downloaded",
                    "novou verzi nejde stáhnout",
                    "die neue Version kann nicht heruntergeladen werden"
                ),
                why,
            )
        };
        let mut c = self.curl();
        c.args(["--max-filesize", &LARGEST.to_string(), "--output"]);
        c.arg(&file).arg(&package.address);
        c.stdin(Stdio::null()).stdout(Stdio::null());
        let child = c.stderr(Stdio::piped()).spawn();
        let child = child.map_err(|e| not_downloaded(e.to_string()))?;
        finish(child, Duration::from_secs(1800), stop, &|| {
            let size = fs::metadata(&file).map_or(0, |m| m.len());
            progress((size * 100 / package.size).min(100));
        })
        .map_err(not_downloaded)?;
        let sum = checksum(&file).map_err(|e| not_downloaded(e.to_string()))?;
        if sum != package.sha256 {
            return Err(not_downloaded(tr!(
                "the file is damaged",
                "soubor je poškozený",
                "die Datei ist beschädigt"
            )));
        }
        progress(100);
        Ok(file)
    }

    /// The installer replaces the files itself as soon as this program ends, and starts
    /// the new one.
    #[cfg(windows)]
    fn replace(
        &self,
        file: &Path,
        _work: &Path,
        place: &Path,
        _version: &str,
        _stop: &AtomicBool,
    ) -> Result<Command, String> {
        let mut c = Command::new(file);
        c.args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/START=1"]);
        c.arg(format!("/LANG={}", crate::lang::get().id()));
        // the canonical name of a folder is unknown to older programs
        let folder = place.display().to_string();
        c.arg(format!(
            "/DIR={}",
            folder.strip_prefix(r"\\?\").unwrap_or(&folder)
        ));
        c.stdin(Stdio::null()).stdout(Stdio::null());
        c.stderr(Stdio::null());
        Ok(c)
    }

    #[cfg(not(windows))]
    fn replace(
        &self,
        file: &Path,
        work: &Path,
        place: &Path,
        version: &str,
        stop: &AtomicBool,
    ) -> Result<Command, String> {
        let not_unpacked = |why: String| {
            failed(
                tr!(
                    "the new version can not be unpacked",
                    "novou verzi nejde rozbalit",
                    "die neue Version kann nicht entpackt werden"
                ),
                why,
            )
        };
        let new = work.join("new");
        fs::create_dir(&new).map_err(|e| not_unpacked(e.to_string()))?;
        let moves = if cfg!(target_os = "macos") {
            let (disk, app) = (work.join("disk"), new.join("Hradlo.app"));
            let mut c = tool("/usr/bin/hdiutil");
            c.args(["attach", "-nobrowse", "-readonly", "-noautoopen"]);
            c.arg("-mountpoint").arg(&disk).arg(file);
            run(&mut c, stop).map_err(not_unpacked)?;
            let mut copy = tool("/usr/bin/ditto");
            let copied = run(copy.arg(disk.join("Hradlo.app")).arg(&app), stop);
            // also after a failure, otherwise the disk would stay in the Finder
            let mut c = tool("/usr/bin/hdiutil");
            let _ = run(
                c.arg("detach").arg("-force").arg(&disk),
                &AtomicBool::new(false),
            );
            copied.map_err(not_unpacked)?;
            starts(&app.join("Contents/MacOS/hradlo"), version, stop)?;
            vec![(place.to_path_buf(), app)]
        } else {
            let mut c = tool("tar");
            c.arg("-xzf").arg(file).arg("-C").arg(&new);
            run(&mut c, stop).map_err(not_unpacked)?;
            let folder = new.join("hradlo");
            starts(&folder.join("hradlo"), version, stop)?;
            let files = fs::read_dir(&folder).map_err(|e| not_unpacked(e.to_string()))?;
            let files = files.flatten().map(|f| match f.file_name() {
                // the user may have given the program another name
                name if name == "hradlo" => (self.program.clone(), f.path()),
                name => (place.join(name), f.path()),
            });
            files.collect()
        };
        if stop.load(Ordering::SeqCst) {
            return Err(interrupted());
        }
        swap(&moves, &work.join("old")).map_err(|e| {
            failed(
                tr!(
                    "the old version can not be replaced, it stays as it was",
                    "starou verzi nejde nahradit, zůstala beze změny",
                    "die alte Version kann nicht ersetzt werden, sie bleibt unverändert"
                ),
                e,
            )
        })?;
        Ok(if cfg!(target_os = "macos") {
            let mut c = tool("/usr/bin/open");
            c.arg("-n").arg(place);
            c
        } else {
            Command::new(&self.program)
        })
    }
}

fn described_news(release: &Value) -> News {
    let text = |key: &str| release[key].as_str().unwrap_or("");
    News {
        version: text("tag_name").trim_start_matches('v').into(),
        description: text("body").into(),
    }
}

/// Next to the application, only a folder in Linux may be on another disk than its parent.
fn work_folder(place: &Path) -> PathBuf {
    if cfg!(any(windows, target_os = "macos")) {
        place.with_file_name(WORK)
    } else {
        place.join(WORK)
    }
}

fn writable(folder: &Path) -> bool {
    let trial = folder.join(format!("{WORK}-{}", std::process::id()));
    fs::create_dir(&trial)
        .and_then(|_| fs::remove_dir(&trial))
        .is_ok()
}

fn checksum(file: &Path) -> io::Result<String> {
    let sum = Sha256::digest(fs::read(file)?);
    Ok(sum.iter().map(|b| format!("{b:02x}")).collect())
}

/// The new program has to run on this computer and be what the release says.
#[cfg(not(windows))]
fn starts(program: &Path, version: &str, stop: &AtomicBool) -> Result<(), String> {
    let said = run(tool(program).arg("--version"), stop);
    let problem = match said {
        Ok(v) if v.trim() == format!("Hradlo {version}") => return Ok(()),
        Ok(v) => v.trim().to_string(),
        Err(e) => e,
    };
    Err(failed(
        tr!(
            "the new version does not start here",
            "nová verze se tu nespustí",
            "die neue Version startet hier nicht"
        ),
        problem,
    ))
}

/// Puts new files (or folders) in place of others, all of them or none. The replaced ones
/// stay in `old`.
#[cfg(not(windows))]
fn swap(moves: &[(PathBuf, PathBuf)], old: &Path) -> io::Result<()> {
    fs::create_dir(old)?;
    let kept = |i: usize| old.join(i.to_string());
    let mut result = Ok(());
    let mut done = 0;
    for (i, (target, new)) in moves.iter().enumerate() {
        if target.exists() {
            result = fs::rename(target, kept(i));
        }
        result = result.and_then(|_| fs::rename(new, target));
        if result.is_err() {
            break;
        }
        done = i + 1;
    }
    if result.is_err() {
        for (i, (target, new)) in moves.iter().enumerate().take(done + 1).rev() {
            if i < done {
                fs::rename(target, new)?;
            }
            if kept(i).exists() {
                fs::rename(kept(i), target)?;
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn updates() -> Updates {
        Updates {
            latest: LATEST.into(),
            history: HISTORY.into(),
            page: PAGE.into(),
            packages: PACKAGES.into(),
            version: "0.9.1".into(),
            program: "/nowhere/hradlo".into(),
        }
    }

    #[test]
    fn versions() {
        for (a, b, expected) in [
            ("0.9.2", "0.9.1", true),
            ("0.10.0", "0.9.1", true),
            ("1.0.0", "0.9.1", true),
            ("0.9.1", "0.9.1", false),
            ("0.9.0", "0.9.1", false),
            ("0.8.9", "0.9.1", false),
            ("1.0", "0.9.1", false),
            ("1.0.0-beta", "0.9.1", false),
            ("", "0.9.1", false),
        ] {
            assert_eq!(newer(a, b), expected, "{a} {b}");
        }
        assert!(numbers(env!("CARGO_PKG_VERSION")).is_some());
    }

    #[test]
    fn only_a_package_that_can_be_checked() {
        let good = json!({
            "browser_download_url": format!("{PACKAGES}v1.0.0/x"), "size": 5,
            "digest": format!("sha256:{}", "A1".repeat(32)),
        });
        let p = updates().package(&good).unwrap();
        assert_eq!((p.size, p.sha256), (5, "a1".repeat(32)));
        for (key, value) in [
            ("browser_download_url", json!("https://example.com/x")),
            ("browser_download_url", json!(null)),
            ("size", json!(0)),
            ("size", json!(LARGEST)),
            ("digest", json!(null)),
            ("digest", json!("sha256:a1")),
            ("digest", json!(format!("md5:{}", "a1".repeat(32)))),
            ("digest", json!(format!("sha256:{}", "x1".repeat(32)))),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            assert_eq!(updates().package(&bad), None, "{bad}");
        }
    }

    #[test]
    fn news_without_marks() {
        let text = "Intro.\r\n\r\n## New\r\n\r\n- **Bold:** see [the page](https://x.y/z) and `code`.\r\n\r\n\
            ## What to download\r\n\r\n| a |\r\n\r\n<!-- cs\r\nÚvod.\r\n\r\n## Nové\r\n- Něco.\r\n-->\r\n";
        let expected = |all: [(&'static str, &str); 3]| all.map(|(k, t)| (k, t.to_string()));
        let english = expected([
            ("text", "Intro."),
            ("heading", "New"),
            ("item", "Bold: see the page and code."),
        ]);
        assert_eq!(news(text, "en"), english);
        assert_eq!(news(text, "de"), english, "a missing language");
        let czech = [("text", "Úvod."), ("heading", "Nové"), ("item", "Něco.")];
        assert_eq!(news(text, "cs"), expected(czech));
        assert_eq!(news("", "en"), []);
    }

    /// The notes of every release since 0.2.22 say the same in all languages.
    #[test]
    fn release_notes_in_all_languages() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/release_notes");
        for f in fs::read_dir(folder).unwrap() {
            let file = f.unwrap().path();
            let version = file.file_stem().unwrap().to_string_lossy().into_owned();
            if !newer(&version, "0.2.21") {
                continue;
            }
            let text = fs::read_to_string(&file).unwrap();
            let [en, cs, de] = ["en", "cs", "de"].map(|l| news(&text, l));
            let kinds = |n: &[(&'static str, String)]| n.iter().map(|l| l.0).collect::<Vec<_>>();
            assert!(en.len() > 1 && text.contains(DOWNLOADS), "{version}");
            for other in [&cs, &de] {
                assert_eq!(kinds(other), kinds(&en), "{version}");
                assert_ne!(other[0], en[0], "{version}: a language is missing");
            }
        }
    }

    #[test]
    fn checksum_of_a_file() {
        let file = std::env::temp_dir().join(format!("hradlo-sum-{}", std::process::id()));
        fs::write(&file, "abc").unwrap();
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(checksum(&file).unwrap(), expected);
        fs::remove_file(file).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn all_files_are_replaced_or_none() {
        let folder = std::env::temp_dir().join(format!("hradlo-swap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for f in ["app/data", "new/data"] {
            fs::create_dir_all(folder.join(f)).unwrap();
            fs::write(folder.join(f).join("x"), f).unwrap();
            fs::write(folder.join(f).with_file_name("program"), f).unwrap();
        }
        let read = |f: &str| fs::read_to_string(folder.join(f)).unwrap();
        let pair = |f: &str| (folder.join("app").join(f), folder.join("new").join(f));
        // the third new file does not exist
        let moves = [pair("program"), pair("data"), pair("missing")];
        assert!(swap(&moves, &folder.join("old")).is_err());
        assert_eq!(read("app/program"), "app/data");
        assert_eq!(read("app/data/x"), "app/data");
        assert_eq!(read("new/program"), "new/data");

        swap(&moves[..2], &folder.join("old2")).unwrap();
        assert_eq!(read("app/program"), "new/data");
        assert_eq!(read("app/data/x"), "new/data");
        assert_eq!(read("old2/0"), "app/data");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn program_from_the_source_is_not_replaced() {
        let release = Release {
            version: "1.0.0".into(),
            package: None,
            news: vec![],
        };
        let u = Updates {
            program: std::env::current_exe().unwrap(),
            ..updates()
        };
        assert_eq!(u.place(), None);
        assert!(!u.can_install(&release));
        assert!(u
            .install(&release, &AtomicBool::new(false), &|_| {})
            .is_err());
    }
}
