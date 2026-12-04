//! The pinned builds of ripgrep and universal-ctags (`tools/manifest.toml`, embedded at build
//! time) and the download of one of them into PRISM's own tools folder: fetch the archive, check
//! its SHA-256 against the manifest, unpack the one program, never touch anything system-wide and
//! never need administrator rights. The release workflow reads the same manifest
//! (`scripts/fetch-tools.sh`) to put the programs into every artifact.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// The manifest that ships inside the program.
pub const EMBEDDED_MANIFEST: &str = include_str!("../../tools/manifest.toml");

/// Largest archive PRISM downloads (the pinned ones are 2 to 4 MB).
const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
/// Largest program PRISM unpacks from an archive.
const MAX_PROGRAM_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub manifest_version: u32,
    #[serde(rename = "tool")]
    pub tools: Vec<ToolEntry>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ToolEntry {
    /// `rg` or `ctags`.
    pub id: String,
    pub name: String,
    pub license: String,
    pub homepage: String,
    #[serde(rename = "build")]
    pub builds: Vec<Build>,
    /// Matching source archives of the builds (GPL programs); the release attaches them.
    #[serde(rename = "source", default)]
    pub sources: Vec<SourceArchive>,
}

/// The source code of one build, attached to the release as `asset`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct SourceArchive {
    pub version: String,
    pub asset: String,
    pub url: String,
    pub sha256: String,
}

/// One pinned archive for one kind of computer.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Build {
    /// `windows-x86_64`, `macos-arm64` or `linux-x86_64`.
    pub platform: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
    /// `zip` or `tar.gz`.
    pub format: String,
    /// The program's path inside the archive.
    pub member: String,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let m: Manifest = toml::from_str(text).map_err(|e| format!("tools manifest: {e}"))?;
        for t in &m.tools {
            for b in &t.builds {
                if b.sha256.len() != 64 || !b.sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return Err(format!(
                        "tools manifest: {} {}: sha256 is not 64 hex digits",
                        t.id, b.platform
                    ));
                }
                if t.license.starts_with("GPL") && !t.sources.iter().any(|x| x.version == b.version)
                {
                    return Err(format!(
                        "tools manifest: {} {}: no source archive for version {}",
                        t.id, b.platform, b.version
                    ));
                }
                if !matches!(b.format.as_str(), "zip" | "tar.gz") {
                    return Err(format!(
                        "tools manifest: {} {}: unknown format {}",
                        t.id, b.platform, b.format
                    ));
                }
            }
            for x in &t.sources {
                if x.sha256.len() != 64 || !x.sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return Err(format!(
                        "tools manifest: {} source {}: sha256 is not 64 hex digits",
                        t.id, x.version
                    ));
                }
            }
        }
        Ok(m)
    }

    /// The manifest embedded in this program.
    pub fn embedded() -> Manifest {
        Manifest::parse(EMBEDDED_MANIFEST).expect("tools/manifest.toml is valid")
    }

    pub fn tool(&self, id: &str) -> Option<&ToolEntry> {
        self.tools.iter().find(|t| t.id == id)
    }

    /// The pinned build of `id` for `platform`.
    pub fn build(&self, id: &str, platform: &str) -> Option<(&ToolEntry, &Build)> {
        let t = self.tool(id)?;
        let b = t.builds.iter().find(|b| b.platform == platform)?;
        Some((t, b))
    }
}

/// The manifest's name for this computer, or `None` when PRISM has no pinned build for it.
pub fn current_platform() -> Option<&'static str> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Some("windows-x86_64")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("macos-arm64")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x86_64")
    } else {
        None
    }
}

/// `rg` becomes `rg.exe` on Windows.
pub fn program_file_name(id: &str) -> String {
    if cfg!(windows) {
        format!("{id}.exe")
    } else {
        id.to_string()
    }
}

/// Where a download of `build` lands: `<tools home>/<version>/<program>`.
pub fn download_target(tools_home: &Path, id: &str, build: &Build) -> PathBuf {
    tools_home.join(&build.version).join(program_file_name(id))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Checks `bytes` against the pinned hash.
pub fn verify_hash(bytes: &[u8], expected: &str) -> Result<(), String> {
    let actual = sha256_hex(bytes);
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "the download does not match the pinned SHA-256 (expected {expected}, got {actual}); \
             PRISM discarded it"
        ))
    }
}

/// Reads the program `member` out of an archive of `format`.
pub fn extract_member(bytes: &[u8], format: &str, member: &str) -> Result<Vec<u8>, String> {
    let wanted = member.replace('\\', "/");
    let mut out = Vec::new();
    match format {
        "tar.gz" => {
            let gz = flate2::read::GzDecoder::new(bytes);
            let mut archive = tar::Archive::new(gz);
            for entry in archive.entries().map_err(|e| e.to_string())? {
                let mut entry = entry.map_err(|e| e.to_string())?;
                let path = entry.path().map_err(|e| e.to_string())?;
                if path
                    .to_string_lossy()
                    .replace('\\', "/")
                    .trim_start_matches("./")
                    == wanted
                {
                    entry
                        .by_ref()
                        .take(MAX_PROGRAM_BYTES)
                        .read_to_end(&mut out)
                        .map_err(|e| e.to_string())?;
                    return Ok(out);
                }
            }
        }
        "zip" => {
            let mut archive =
                zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
            let mut file = archive
                .by_name(&wanted)
                .map_err(|_| format!("`{member}` is not in the archive"))?;
            file.by_ref()
                .take(MAX_PROGRAM_BYTES)
                .read_to_end(&mut out)
                .map_err(|e| e.to_string())?;
            return Ok(out);
        }
        other => return Err(format!("unknown archive format {other}")),
    }
    Err(format!("`{member}` is not in the archive"))
}

/// Unpacks the verified `archive` and writes the program to `target` (executable on Unix).
/// Written to a temp file and renamed, so a half-written program is never left behind.
pub fn install_from_archive(archive: &[u8], build: &Build, target: &Path) -> Result<(), String> {
    verify_hash(archive, &build.sha256)?;
    let program = extract_member(archive, &build.format, &build.member)?;
    if program.is_empty() {
        return Err("the program in the archive is empty".into());
    }
    let dir = target.parent().ok_or("no folder for the tool")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    crate::fs_util::atomic_write(target, &program)
        .map_err(|e| format!("cannot write {}: {e}", target.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(target, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Downloads `id` for `platform` into `tools_home` (`<app data>/prism/tools`), fetching the archive
/// with `fetch` (the in-process HTTP client in the app; a local server in tests). Returns the path
/// of the program.
pub fn download_tool(
    manifest: &Manifest,
    id: &str,
    platform: &str,
    tools_home: &Path,
    fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<PathBuf, String> {
    let (entry, build) = manifest
        .build(id, platform)
        .ok_or_else(|| format!("PRISM has no pinned build of `{id}` for this computer."))?;
    let archive = fetch(&build.url)
        .map_err(|e| format!("could not download {} from {}: {e}", entry.name, build.url))?;
    let target = download_target(tools_home, id, build);
    install_from_archive(&archive, build, &target)?;
    Ok(target)
}

/// [`download_tool`] over the network for this computer, with the embedded manifest.
pub fn download_tool_here(id: &str, tools_home: &Path) -> Result<PathBuf, String> {
    let platform = current_platform()
        .ok_or("PRISM has no pinned build of this tool for this kind of computer.")?;
    let opts = crate::http::HttpOptions {
        connect_timeout_secs: 15,
        max_time_secs: 300,
        user_agent: Some("prism-orchestrator"),
        ..Default::default()
    };
    download_tool(&Manifest::embedded(), id, platform, tools_home, &|url| {
        crate::http::download(url, &opts, MAX_ARCHIVE_BYTES)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tar_gz(member: &str, body: &[u8]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(body.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        b.append_data(&mut h, member, body).unwrap();
        b.into_inner().unwrap().finish().unwrap()
    }

    fn zip_of(member: &str, body: &[u8]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        w.start_file(member, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(body).unwrap();
        w.finish().unwrap().into_inner()
    }

    fn manifest_for(url: &str, archive: &[u8], format: &str, member: &str) -> Manifest {
        Manifest::parse(&format!(
            r#"manifest_version = 1
[[tool]]
id = "rg"
name = "ripgrep"
license = "MIT"
homepage = "https://example.invalid"
[[tool.build]]
platform = "linux-x86_64"
version = "9.9.9"
url = "{url}"
sha256 = "{}"
format = "{format}"
member = "{member}"
"#,
            sha256_hex(archive)
        ))
        .unwrap()
    }

    #[test]
    fn the_embedded_manifest_pins_every_tool_on_every_platform() {
        let m = Manifest::embedded();
        for id in ["rg", "ctags"] {
            for platform in ["windows-x86_64", "macos-arm64", "linux-x86_64"] {
                let (_, b) = m
                    .build(id, platform)
                    .unwrap_or_else(|| panic!("{id} {platform}"));
                assert!(b.url.starts_with("https://github.com/"), "{}", b.url);
                assert_eq!(b.sha256.len(), 64);
                assert!(!b.version.is_empty());
            }
        }
        assert_eq!(m.tool("rg").unwrap().license, "MIT OR Unlicense");
        assert_eq!(m.tool("ctags").unwrap().license, "GPL-2.0-or-later");
        // The script reads the same file with awk: every build line is one `key = "value"`.
        let (_, b) = m.build("ctags", "windows-x86_64").unwrap();
        assert_eq!(b.member, "ctags.exe");
        // Every GPL build has its source pinned, with the asset name the release uses.
        let ctags = m.tool("ctags").unwrap();
        for build in &ctags.builds {
            let src = ctags
                .sources
                .iter()
                .find(|x| x.version == build.version)
                .unwrap();
            assert!(
                src.asset.starts_with("universal-ctags-") && src.asset.ends_with("-source.tar.gz")
            );
            assert_eq!(src.sha256.len(), 64);
        }
    }

    #[test]
    fn a_bad_manifest_is_refused() {
        let bad_hash = EMBEDDED_MANIFEST.replacen("54268ab4", "zzzzzzzz", 1);
        assert!(Manifest::parse(&bad_hash).unwrap_err().contains("sha256"));
        let bad_format = EMBEDDED_MANIFEST.replacen("format = \"zip\"", "format = \"rar\"", 1);
        assert!(Manifest::parse(&bad_format).unwrap_err().contains("format"));
        assert!(Manifest::parse("not = [valid").is_err());
        // A GPL build without its source is refused.
        let no_source = EMBEDDED_MANIFEST.replacen(
            "version = \"6.2.1\"\nasset",
            "version = \"0.0.0\"\nasset",
            1,
        );
        assert!(Manifest::parse(&no_source)
            .unwrap_err()
            .contains("no source archive"));
    }

    #[test]
    fn extracts_from_tar_gz_and_zip() {
        let t = tar_gz("dir/rg", b"BINARY");
        assert_eq!(extract_member(&t, "tar.gz", "dir/rg").unwrap(), b"BINARY");
        assert!(extract_member(&t, "tar.gz", "dir/other").is_err());
        let z = zip_of("dir/rg.exe", b"EXE");
        assert_eq!(extract_member(&z, "zip", "dir/rg.exe").unwrap(), b"EXE");
        assert!(extract_member(&z, "zip", "nope").is_err());
    }

    #[test]
    fn a_hash_mismatch_is_refused_and_leaves_nothing() {
        let archive = tar_gz("dir/rg", b"BINARY");
        let mut m = manifest_for("http://x/rg.tar.gz", &archive, "tar.gz", "dir/rg");
        m.tools[0].builds[0].sha256 = sha256_hex(b"something else");
        let home = crate::test_tmp::TempDir::new("nav-dl");
        let err = download_tool(&m, "rg", "linux-x86_64", home.path(), &|_| {
            Ok(archive.clone())
        })
        .unwrap_err();
        assert!(err.contains("does not match the pinned SHA-256"), "{err}");
        assert!(!home.path().join("9.9.9").exists());
    }

    #[test]
    fn a_good_download_is_unpacked_into_the_versioned_folder() {
        let archive = tar_gz("dir/rg", b"#!/bin/sh\necho ripgrep 9\n");
        let m = manifest_for("http://x/rg.tar.gz", &archive, "tar.gz", "dir/rg");
        let home = crate::test_tmp::TempDir::new("nav-dl");
        let path = download_tool(&m, "rg", "linux-x86_64", home.path(), &|url| {
            assert_eq!(url, "http://x/rg.tar.gz");
            Ok(archive.clone())
        })
        .unwrap();
        assert_eq!(
            path,
            home.path().join("9.9.9").join(program_file_name("rg"))
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"#!/bin/sh\necho ripgrep 9\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o111,
                0o111
            );
        }
        // No platform build: a clear sentence, no download.
        let err = download_tool(&m, "rg", "macos-arm64", home.path(), &|_| {
            panic!("no fetch")
        })
        .unwrap_err();
        assert!(err.contains("no pinned build"));
    }

    #[test]
    fn downloads_over_http_from_an_in_process_server() {
        use std::io::{BufRead, BufReader};
        use std::net::TcpListener;
        let archive = zip_of("rg.exe", b"EXE-BYTES");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = archive.clone();
        let server = std::thread::spawn(move || {
            // Request 1 redirects, request 2 serves the archive, request 3 is a 404.
            for n in 0..3 {
                let (mut s, _) = listener.accept().unwrap();
                let mut line = String::new();
                let mut r = BufReader::new(s.try_clone().unwrap());
                loop {
                    line.clear();
                    r.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                }
                let head = match n {
                    0 => format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/real.zip\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    ),
                    1 => format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    ),
                    _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string(),
                };
                s.write_all(head.as_bytes()).unwrap();
                if n == 1 {
                    s.write_all(&body).unwrap();
                }
            }
        });
        let url = format!("http://127.0.0.1:{port}/rg.zip");
        let m = manifest_for(&url, &archive, "zip", "rg.exe");
        let home = crate::test_tmp::TempDir::new("nav-dl");
        let opts = crate::http::HttpOptions {
            connect_timeout_secs: 5,
            max_time_secs: 20,
            ..Default::default()
        };
        let path = download_tool(&m, "rg", "linux-x86_64", home.path(), &|u| {
            crate::http::download(u, &opts, 1024 * 1024)
        })
        .unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"EXE-BYTES");
        let err = download_tool(&m, "rg", "linux-x86_64", home.path(), &|u| {
            crate::http::download(u, &opts, 1024 * 1024)
        })
        .unwrap_err();
        assert!(err.contains("404"), "{err}");
        server.join().unwrap();
    }
}
