//! Skills to work on the files of a [`Workspace`].
//!
//! | Skill | Approval |
//! |---|---|
//! | `list_files` | no |
//! | `read_file` | no |
//! | `create_file`, which never replaces a file | no |
//! | `replace_own_file`, only on files that the same agent created and that nobody changed since | no |
//! | `replace_file` | yes |
//!
//! What agents read is sent to their LLM: only put in the workspace what its
//! provider may see.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use engine::{BoxError, Skill};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::text::{part, split, split_start};

/// Files listed at once.
const MAX_FILES: usize = 200;
/// Size of the biggest file that can be read, in bytes.
const MAX_SIZE: u64 = 1024 * 1024;

/// Where files created by agents are remembered. Agents can't access it, as it is
/// hidden.
const CREATED: &str = ".created_by_agents.json";

/// A directory that agents can't get out of. Symbolic links are not followed.
///
/// Hidden files, whose name starts with a dot, can't be seen nor written: they
/// often hold settings and secrets.
#[derive(Debug, Clone)]
pub struct Workspace {
    directory: Arc<Dir>,
    /// Held while [`CREATED`] and the files it describes change.
    writing: Arc<Mutex<()>>,
}

/// Files created by agents, by path.
type Created = BTreeMap<PathBuf, Origin>;

#[derive(Serialize, Deserialize)]
struct Origin {
    owner: Uuid,
    /// Fingerprint of what the owner last wrote, to notice other changes.
    sha256: String,
}

impl Origin {
    fn new(owner: Uuid, content: &[u8]) -> Self {
        Self {
            owner,
            sha256: fingerprint(content),
        }
    }
}

fn fingerprint(content: &[u8]) -> String {
    Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl Workspace {
    /// Opens a directory, creating it if needed.
    ///
    /// # Errors
    ///
    /// Any error from the file system.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        std::fs::create_dir_all(&path)?;
        let directory = Dir::open_ambient_dir(path, ambient_authority())?;
        Ok(Self {
            directory: Arc::new(directory),
            writing: Arc::default(),
        })
    }

    /// The skills of `owner` working on this directory.
    ///
    /// Files are remembered as created by their owner, which must thus stay the
    /// same after a restart.
    pub fn skills(&self, owner: Uuid) -> Vec<Box<dyn Skill>> {
        vec![
            Box::new(ListFiles(self.clone())),
            Box::new(ReadFile(self.clone())),
            Box::new(CreateFile(self.clone(), owner)),
            Box::new(ReplaceOwnFile(self.clone(), owner)),
            Box::new(ReplaceFile(self.clone(), owner)),
        ]
    }

    fn list(&self, path: &str) -> Result<String, BoxError> {
        let mut names = Vec::new();
        for entry in self.directory.read_dir(self.relative(path)?)? {
            let entry = entry?;
            let mut name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if entry.file_type()?.is_dir() {
                name.push('/');
            }
            names.push(name);
        }
        names.sort();

        if names.is_empty() {
            return Ok("(empty directory)".into());
        }
        let hidden = names.len().saturating_sub(MAX_FILES);
        names.truncate(MAX_FILES);
        if hidden > 0 {
            names.push(format!("[{hidden} more not shown]"));
        }
        Ok(names.join("\n"))
    }

    /// Reads a part of a file, from the character `start`.
    fn read(&self, path: &str, start: usize) -> Result<String, BoxError> {
        let path = self.file(path)?;
        // Checked before opening: opening a pipe would block.
        if !self.directory.metadata(&path)?.is_file() {
            return Err("this is not a file".into());
        }

        let mut bytes = Vec::new();
        self.directory
            .open(&path)?
            .take(MAX_SIZE + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_SIZE {
            return Err("the file is too big (more than 1 MiB)".into());
        }
        let text = String::from_utf8(bytes).map_err(|_| "this is not a text file")?;
        Ok(part(&text, start))
    }

    fn create(&self, owner: Uuid, path: &str, content: &str) -> Result<(), BoxError> {
        let path = self.file(path)?;
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut created = self.created()?;
        if let Some(parent) = path.parent() {
            self.directory.create_dir_all(parent)?;
        }

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = self
            .directory
            .open_with(&path, &options)
            .map_err(|error| -> BoxError {
                match error.kind() {
                    ErrorKind::AlreadyExists => "it already exists".into(),
                    _ => error.into(),
                }
            })?;
        file.write_all(content.as_bytes())?;

        created.insert(path, Origin::new(owner, content.as_bytes()));
        self.save_created(&created)
    }

    /// Replaces any file, as allowed by a human.
    fn replace(&self, owner: Uuid, path: &str, content: &str) -> Result<(), BoxError> {
        let path = self.file(path)?;
        if !self.directory.symlink_metadata(&path)?.is_file() {
            return Err("this is not a file".into());
        }
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut created = self.created()?;
        self.write(&path, content)?;

        // It does not become the owner of what it did not create.
        match created.get_mut(&path) {
            Some(origin) if origin.owner == owner => {
                *origin = Origin::new(owner, content.as_bytes());
                self.save_created(&created)
            }
            _ => Ok(()),
        }
    }

    /// Replaces a file, only if its content was written by `owner`.
    fn replace_own(&self, owner: Uuid, path: &str, content: &str) -> Result<(), BoxError> {
        let path = self.file(path)?;
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut created = self.created()?;
        let Some(origin) = created
            .get_mut(&path)
            .filter(|origin| origin.owner == owner)
        else {
            return Err("you did not create this file: use replace_file".into());
        };
        if fingerprint(&self.directory.read(&path)?) != origin.sha256 {
            return Err("someone changed this file since you wrote it: read it, then use replace_file while keeping their changes".into());
        }

        self.write(&path, content)?;
        *origin = Origin::new(owner, content.as_bytes());
        self.save_created(&created)
    }

    fn created(&self) -> Result<Created, BoxError> {
        match self.directory.read(CREATED) {
            Ok(json) => Ok(serde_json::from_slice(&json)
                .map_err(|error| format!("{CREATED} is damaged: {error}"))?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Created::new()),
            Err(error) => Err(error.into()),
        }
    }

    fn save_created(&self, created: &Created) -> Result<(), BoxError> {
        let json = serde_json::to_string_pretty(created)?;
        Ok(self.write(Path::new(CREATED), &json)?)
    }

    /// Writes a file at once, so that its previous content can't be half lost.
    fn write(&self, path: &Path, content: &str) -> io::Result<()> {
        let mut name = std::ffi::OsString::from(".");
        name.push(path.file_name().unwrap_or_default());
        name.push(".tmp");
        let temporary = path.with_file_name(name);
        let result = self
            .directory
            .write(&temporary, content)
            .and_then(|()| self.directory.rename(&temporary, &self.directory, path));
        if result.is_err() {
            let _ = self.directory.remove_file(&temporary);
        }
        result
    }

    /// Checks a path given by an agent. Empty means the workspace itself.
    ///
    /// [`Dir`] already prevents from getting out of it: this gives clearer
    /// errors, and protects hidden files, to which a link could lead.
    fn relative(&self, path: &str) -> Result<PathBuf, BoxError> {
        let mut checked = PathBuf::from(".");
        for component in Path::new(path.trim()).components() {
            match component {
                Component::CurDir => continue,
                Component::Normal(name) if name.to_string_lossy().starts_with('.') => {
                    return Err("hidden files are not accessible".into());
                }
                Component::Normal(name) => checked.push(name),
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err("the path must be relative to the workspace, without \"..\"".into());
                }
            }
            match self.directory.symlink_metadata(&checked) {
                Ok(metadata) if metadata.is_symlink() => {
                    return Err("symbolic links are not followed".into());
                }
                // Files to create don't exist yet.
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
        }
        Ok(checked)
    }

    /// Same as [`relative`](Self::relative), but the path can't be the workspace
    /// itself.
    fn file(&self, path: &str) -> Result<PathBuf, BoxError> {
        let path = self.relative(path)?;
        if path.file_name().is_none() {
            return Err("the path of the file is missing".into());
        }
        Ok(path)
    }
}

struct ListFiles(Workspace);

impl Skill for ListFiles {
    fn name(&self) -> &str {
        "list_files"
    }

    fn description(&self) -> &str {
        "Lists a directory of the workspace. Names of directories end with \"/\". \
         The input is the relative path of the directory, or nothing for the workspace itself."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        self.0.list(input)
    }
}

struct ReadFile(Workspace);

impl Skill for ReadFile {
    fn name(&self) -> &str {
        "read_file"
    }

    fn description(&self) -> &str {
        "Reads a text file of the workspace. The input is its relative path. Long files are read \
         in parts: the output then ends with the character to continue from, to be given alone on \
         a second line of the input."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let (path, start) = split_start(input)?;
        self.0.read(path, start)
    }
}

struct CreateFile(Workspace, Uuid);

impl Skill for CreateFile {
    fn name(&self) -> &str {
        "create_file"
    }

    fn description(&self) -> &str {
        "Creates a text file in the workspace, and its directories if needed. Fails if the file \
         exists. The first line of the input is its relative path, the following ones its content."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let (path, content) = split(input);
        self.0.create(self.1, path, content)?;
        Ok("file created".into())
    }
}

struct ReplaceOwnFile(Workspace, Uuid);

impl Skill for ReplaceOwnFile {
    fn name(&self) -> &str {
        "replace_own_file"
    }

    fn description(&self) -> &str {
        "Same as replace_file without any approval, but only for files that you created and that \
         nobody changed since."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let (path, content) = split(input);
        self.0.replace_own(self.1, path, content)?;
        Ok("file replaced".into())
    }
}

struct ReplaceFile(Workspace, Uuid);

impl Skill for ReplaceFile {
    fn name(&self) -> &str {
        "replace_file"
    }

    fn description(&self) -> &str {
        "Replaces the whole content of an existing text file of the workspace. The first line of \
         the input is its relative path, the following ones its new content."
    }

    fn requires_approval(&self) -> bool {
        true
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let (path, content) = split(input);
        self.0.replace(self.1, path, content)?;
        Ok("file replaced".into())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use uuid::Uuid;

    use super::*;
    use crate::text::MAX_CHARS;

    const OWNER: Uuid = Uuid::from_u128(1);
    const OTHER: Uuid = Uuid::from_u128(2);

    /// A workspace next to a secret file, both deleted at the end of the test.
    struct Fixture {
        root: PathBuf,
        skills: Vec<Box<dyn Skill>>,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("skills-test-{}", Uuid::new_v4()));
            let skills = Workspace::open(root.join("workspace"))
                .unwrap()
                .skills(OWNER);
            fs::write(root.join("secret.txt"), "secret").unwrap();
            Self { root, skills }
        }

        /// Opens the same workspace again, for this owner.
        fn restart(&mut self, owner: Uuid) {
            self.skills = Workspace::open(self.path("")).unwrap().skills(owner);
        }

        fn path(&self, name: &str) -> PathBuf {
            self.root.join("workspace").join(name)
        }

        fn write(&self, name: &str, content: impl AsRef<[u8]>) {
            fs::write(self.path(name), content).unwrap();
        }

        fn run(&mut self, name: &str, input: &str) -> Result<String, String> {
            let skill = self.skills.iter_mut().find(|skill| skill.name() == name);
            skill.unwrap().run(input).map_err(|error| error.to_string())
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn only_replacing_needs_an_approval() {
        let fixture = Fixture::new();
        let sensitive: Vec<_> = fixture
            .skills
            .iter()
            .filter(|skill| skill.requires_approval())
            .map(|skill| skill.name())
            .collect();
        assert_eq!(sensitive, ["replace_file"]);
    }

    #[test]
    fn created_file_can_be_listed_and_read() {
        let mut fixture = Fixture::new();
        assert_eq!(fixture.run("list_files", "").unwrap(), "(empty directory)");

        fixture
            .run("create_file", "reports/monday.md\n# Report\n\nÉté\n")
            .unwrap();
        fixture.write("a.txt", "");
        assert_eq!(fixture.run("list_files", "").unwrap(), "a.txt\nreports/");
        assert_eq!(
            fixture.run("list_files", "./reports/").unwrap(),
            "monday.md"
        );
        assert_eq!(
            fixture.run("read_file", "reports/monday.md").unwrap(),
            "# Report\n\nÉté\n"
        );
        assert_eq!(
            fixture.run("read_file", "a.txt").unwrap(),
            "(nothing to read)"
        );
    }

    #[test]
    fn creating_never_replaces() {
        let mut fixture = Fixture::new();
        fixture.write("a.txt", "before");
        assert_eq!(
            fixture.run("create_file", "a.txt\nafter").unwrap_err(),
            "it already exists"
        );
        assert_eq!(fs::read_to_string(fixture.path("a.txt")).unwrap(), "before");
    }

    #[test]
    fn replacing_needs_an_existing_file_and_leaves_nothing_else() {
        let mut fixture = Fixture::new();
        assert!(fixture.run("replace_file", "a.txt\nafter").is_err());

        fixture.write("a.txt", "before");
        fixture.run("replace_file", "a.txt\nafter").unwrap();
        assert_eq!(fs::read_to_string(fixture.path("a.txt")).unwrap(), "after");
        assert_eq!(fs::read_dir(fixture.path("")).unwrap().count(), 1);
    }

    #[test]
    fn own_file_can_be_replaced_even_after_a_restart() {
        let mut fixture = Fixture::new();
        fixture.run("create_file", "a/b.txt\none").unwrap();
        fixture.run("replace_own_file", "./a//b.txt\ntwo").unwrap();

        fixture.restart(OWNER);
        fixture.run("replace_own_file", "a/b.txt\nthree").unwrap();
        assert_eq!(fixture.run("read_file", "a/b.txt").unwrap(), "three");
        assert_eq!(fixture.run("list_files", "").unwrap(), "a/");
    }

    #[test]
    fn files_of_others_are_not_own_files() {
        let mut fixture = Fixture::new();
        fixture.write("human.txt", "human");
        fixture.run("create_file", "agent.txt\nagent").unwrap();
        fixture.restart(OTHER);

        for (path, content) in [("human.txt", "human"), ("agent.txt", "agent")] {
            let error = fixture.run("replace_own_file", &format!("{path}\nhacked"));
            assert!(error.unwrap_err().contains("use replace_file"), "{path}");
            assert_eq!(fixture.run("read_file", path).unwrap(), content);

            // An approval is only for one replacement.
            fixture
                .run("replace_file", &format!("{path}\napproved"))
                .unwrap();
            assert!(fixture.run("replace_own_file", path).is_err(), "{path}");
        }
        // Its content is no longer the one of its owner either.
        fixture.restart(OWNER);
        assert!(fixture.run("replace_own_file", "agent.txt\nx").is_err());
    }

    #[test]
    fn own_file_changed_by_someone_is_protected_until_an_approval() {
        let mut fixture = Fixture::new();
        fixture.run("create_file", "a.txt\none").unwrap();
        fixture.write("a.txt", "one, corrected");
        assert!(fixture.run("replace_own_file", "a.txt\ntwo").is_err());
        assert_eq!(fixture.run("read_file", "a.txt").unwrap(), "one, corrected");

        fixture.run("replace_file", "a.txt\ntwo").unwrap();
        fixture.run("replace_own_file", "a.txt\nthree").unwrap();
        assert_eq!(fixture.run("read_file", "a.txt").unwrap(), "three");
    }

    #[test]
    fn deleted_own_file_must_be_created_again() {
        let mut fixture = Fixture::new();
        fixture.run("create_file", "a.txt\none").unwrap();
        fs::remove_file(fixture.path("a.txt")).unwrap();
        assert!(fixture.run("replace_own_file", "a.txt\ntwo").is_err());
        fixture.run("create_file", "a.txt\ntwo").unwrap();
        fixture.run("replace_own_file", "a.txt\nthree").unwrap();
    }

    #[test]
    fn long_files_are_read_in_parts() {
        let mut fixture = Fixture::new();
        let text = "é".repeat(MAX_CHARS) + "end";
        fixture.write("long.txt", &text);

        let first = fixture.run("read_file", "long.txt").unwrap();
        let expected = "é".repeat(MAX_CHARS) + "\n[continues from character 3500]";
        assert_eq!(first, expected);
        assert_eq!(fixture.run("read_file", "long.txt\n3500").unwrap(), "end");
        assert!(fixture.run("read_file", "long.txt\nabc").is_err());
    }

    #[test]
    fn long_directories_are_cut() {
        let mut fixture = Fixture::new();
        for i in 0..MAX_FILES + 3 {
            fixture.write(&format!("{i:03}"), "");
        }
        let list = fixture.run("list_files", "").unwrap();
        assert_eq!(list.lines().count(), MAX_FILES + 1);
        assert!(list.ends_with("[3 more not shown]"));
    }

    #[test]
    fn unreadable_files_are_errors() {
        let mut fixture = Fixture::new();
        fixture.write("image.png", [0xFF, 0xD8]);
        fixture.write("big.txt", vec![b'a'; MAX_SIZE as usize + 1]);
        fs::create_dir(fixture.path("directory")).unwrap();

        for path in ["image.png", "big.txt", "directory", "missing", "", "."] {
            assert!(fixture.run("read_file", path).is_err(), "{path}");
        }
    }

    #[test]
    fn nothing_outside_of_the_workspace_is_accessible() {
        let mut fixture = Fixture::new();
        let secret = fixture.root.join("secret.txt");
        let absolute = secret.to_str().unwrap().to_owned();
        std::os::unix::fs::symlink(&secret, fixture.path("link.txt")).unwrap();
        std::os::unix::fs::symlink(&fixture.root, fixture.path("link")).unwrap();

        for path in [
            "../secret.txt",
            "a/../../secret.txt",
            &absolute,
            "link.txt",
            "link/secret.txt",
        ] {
            for skill in [
                "read_file",
                "create_file",
                "replace_own_file",
                "replace_file",
            ] {
                let input = if skill == "read_file" {
                    path.to_owned()
                } else {
                    format!("{path}\nhacked")
                };
                assert!(fixture.run(skill, &input).is_err(), "{skill} {path}");
            }
        }
        for path in ["..", "/", "link"] {
            assert!(fixture.run("list_files", path).is_err(), "{path}");
        }
        assert!(fixture.run("create_file", "link/new.txt\nhacked").is_err());

        assert_eq!(fs::read_to_string(&secret).unwrap(), "secret");
        assert!(!fixture.root.join("new.txt").exists());
    }

    #[test]
    fn hidden_files_are_neither_seen_nor_written() {
        let mut fixture = Fixture::new();
        fixture.write(".env", "KEY=secret");
        fs::create_dir(fixture.path(".git")).unwrap();

        assert_eq!(fixture.run("list_files", "").unwrap(), "(empty directory)");
        assert!(fixture.run("list_files", ".git").is_err());
        assert!(fixture.run("read_file", ".env").is_err());
        assert!(fixture.run("replace_file", ".env\nhacked").is_err());
        assert!(
            fixture
                .run("replace_file", &format!("{CREATED}\n{{}}"))
                .is_err()
        );
        assert!(fixture.run("create_file", ".git/config\nhacked").is_err());
    }

    #[test]
    fn hidden_files_are_not_accessible_through_links() {
        let mut fixture = Fixture::new();
        fixture.write(".env", "KEY=secret");
        fs::create_dir(fixture.path(".git")).unwrap();
        std::os::unix::fs::symlink(".env", fixture.path("file")).unwrap();
        std::os::unix::fs::symlink(".git", fixture.path("directory")).unwrap();

        assert!(fixture.run("read_file", "file").is_err());
        assert!(fixture.run("replace_file", "file\nhacked").is_err());
        assert!(fixture.run("list_files", "directory").is_err());
        assert!(
            fixture
                .run("create_file", "directory/config\nhacked")
                .is_err()
        );
    }
}
