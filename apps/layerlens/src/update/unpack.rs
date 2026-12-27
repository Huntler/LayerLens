//! Unpacking the archives of the packages. Nothing may land outside the folder they are unpacked into, and links
//! are refused: our packages have none.

use std::fs::File;
use std::io;
use std::path::{Component, Path};

/// The bits of a Unix mode that say what a file is, and those of a symbolic link.
const FILE_KIND: u32 = 0o170_000;
const LINK: u32 = 0o120_000;

/// Whether a path of an archive stays inside the folder.
fn inside(path: &Path) -> bool {
    path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

fn refused(name: &str) -> String {
    format!("The archive has an entry that is not allowed: {name}")
}

fn broken(error: impl std::fmt::Display) -> String {
    format!("The archive can't be unpacked: {error}")
}

/// Unpacks a `.tar.gz` into `into`.
pub fn tar_gz(archive: &Path, into: &Path) -> Result<(), String> {
    let file = File::open(archive).map_err(broken)?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in tar.entries().map_err(broken)? {
        let mut entry = entry.map_err(broken)?;
        let path = entry.path().map_err(broken)?.into_owned();
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) || !inside(&path) || !entry.unpack_in(into).map_err(broken)? {
            return Err(refused(&path.display().to_string()));
        }
    }
    Ok(())
}

/// Unpacks a `.zip` into `into`.
pub fn zip(archive: &Path, into: &Path) -> Result<(), String> {
    let mut zip = ::zip::ZipArchive::new(File::open(archive).map_err(broken)?).map_err(broken)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(broken)?;
        // Windows tools may write either kind of slash.
        let name = entry.name().replace('\\', "/");
        let link = entry.unix_mode().is_some_and(|m| m & FILE_KIND == LINK);
        if link || !inside(Path::new(&name)) || name.contains(':') {
            return Err(refused(&name));
        }
        let path = into.join(&name);
        if name.ends_with('/') {
            std::fs::create_dir_all(&path).map_err(broken)?;
            continue;
        }
        path.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(broken)?;
        let mut file = File::create(&path).map_err(broken)?;
        io::copy(&mut entry, &mut file).map_err(broken)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// A `.tar.gz` with one entry, its name written as it is, unchecked.
    fn evil_tar(file: &Path, name: &str, link: Option<&str>) {
        let out = flate2::write::GzEncoder::new(File::create(file).expect("created"), flate2::Compression::fast());
        let mut tar = tar::Builder::new(out);
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        if let Some(target) = link {
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_link_name(target).expect("a link name");
        }
        header.set_size(if link.is_some() { 0 } else { 4 });
        header.set_mode(0o644);
        header.set_cksum();
        let data: &[u8] = if link.is_some() { b"" } else { b"evil" };
        tar.append(&header, data).expect("appended");
        tar.into_inner().expect("ended").finish().expect("written");
    }

    fn evil_zip(file: &Path, name: &str) {
        let mut zip = ::zip::ZipWriter::new(File::create(file).expect("created"));
        zip.start_file(name, ::zip::write::SimpleFileOptions::default()).expect("started");
        zip.write_all(b"evil").expect("written");
        zip.finish().expect("ended");
    }

    #[test]
    fn entries_that_leave_the_folder_are_refused() {
        let dir = tempfile::tempdir().expect("a folder");
        let into = dir.path().join("into");
        std::fs::create_dir(&into).expect("made");
        let archive = dir.path().join("a");
        for (name, link) in [("../evil", None), ("a/../../evil", None), ("/tmp/evil", None), ("link", Some("/etc")), ("link", Some(".."))] {
            evil_tar(&archive, name, link);
            assert!(tar_gz(&archive, &into).is_err(), "tar {name} {link:?}");
        }
        for name in ["../evil", "a/../../evil", "/tmp/evil", "..\\evil", "C:\\evil"] {
            evil_zip(&archive, name);
            assert!(zip(&archive, &into).is_err(), "zip {name}");
        }
        assert!(!dir.path().join("evil").exists());
        assert_eq!(std::fs::read_dir(&into).expect("listed").count(), 0);
    }

    #[test]
    fn good_archives_are_unpacked() {
        let dir = tempfile::tempdir().expect("a folder");
        let archive = dir.path().join("a");
        evil_tar(&archive, "top/file", None);
        tar_gz(&archive, dir.path()).expect("tar");
        assert_eq!(std::fs::read(dir.path().join("top/file")).expect("there"), b"evil");
        evil_zip(&archive, "other/file");
        zip(&archive, dir.path()).expect("zip");
        assert_eq!(std::fs::read(dir.path().join("other/file")).expect("there"), b"evil");
    }
}
