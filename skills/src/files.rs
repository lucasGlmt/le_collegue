//! Skills to work on the files of a [`Workspace`].
//!
//! | Skill | Approval |
//! |---|---|
//! | `list_files` | no |
//! | `read_file` | no |
//! | `create_file`, which never replaces a file | no |
//! | `create_pdf`, which only replaces those that the same agent made | no |
//! | `replace_own_file`, only on files that the same agent created and that nobody changed since | no |
//! | `replace_file` | yes |
//!
//! Only one agent at a time changes a file, from what it holds now: the others are told to
//! read it again, or to wait. The human is never kept from anything.
//!
//! What agents read is sent to their LLM: only put in the workspace what its
//! provider may see.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use engine::{BoxError, Skill, review::Document};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use typeset::Files;

use crate::projects::{draft_of, is_given, is_written, pdf_of};
use crate::text::{part, split, split_start};

/// Files listed at once.
const MAX_FILES: usize = 200;
/// Size of the biggest file that can be read, in bytes.
const MAX_SIZE: u64 = 1024 * 1024;
/// Size of the biggest image, font or document, in bytes.
pub(crate) const MAX_BINARY_SIZE: u64 = 20 * 1024 * 1024;
/// How many names a path can have. Each folder is opened from the previous ones, so that
/// hundreds of them would keep everyone else from writing for a long time.
const MAX_DEPTH: usize = 32;
/// How long a file is kept for an agent while the human does not answer.
const MAX_HOLD: Duration = Duration::from_secs(60 * 60);
/// Pages of a PDF shown as images.
const MAX_PAGES: usize = 6;
/// Where the fonts of documents are.
const FONTS: &str = "fonts";

/// Where files created by agents are remembered. Agents can't access it, as it is
/// hidden.
const CREATED: &str = ".created_by_agents.json";

/// A directory that agents can't get out of. Symbolic links are not followed.
///
/// Hidden files, whose name starts with a dot, can't be seen nor written: they
/// often hold settings and secrets.
#[derive(Debug, Clone)]
pub struct Workspace {
    pub(crate) directory: Arc<Dir>,
    /// Held while [`CREATED`] and the files it describes change.
    pub(crate) writing: Arc<Mutex<()>>,
    /// The files that an agent asked the human to let it change.
    held: Arc<Mutex<HashMap<PathBuf, Hold>>>,
    /// The names of agents, to tell the others who holds a file.
    names: Arc<Mutex<HashMap<Uuid, String>>>,
}

/// A file kept for an agent.
#[derive(Debug)]
struct Hold {
    /// The [`Session`] that has it.
    session: Uuid,
    owner: Uuid,
    until: Instant,
}

/// What an agent knows of the files, for as long as it runs.
#[derive(Debug)]
struct Session {
    workspace: Workspace,
    id: Uuid,
    owner: Uuid,
    /// Fingerprints of the files as it last read or wrote them.
    known: Mutex<HashMap<PathBuf, String>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        lock(&self.workspace.held).retain(|_, hold| hold.session != self.id);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Session {
    fn learn(&self, path: PathBuf, content: &[u8]) {
        lock(&self.known).insert(path, fingerprint(content));
    }

    fn read(&self, input: &str) -> Result<String, BoxError> {
        let (path, start) = split_start(input)?;
        // Before the text: a change meanwhile has to be noticed.
        let seen = self.workspace.content(path).map(|it| fingerprint(&it));
        let text = self.workspace.read(path, start)?;
        // With the next parts of a file that changed, the first ones are outdated.
        if start == 0 {
            lock(&self.known).insert(self.workspace.file(path)?, seen?);
        }
        Ok(text)
    }

    fn create(&self, path: &str, content: &str) -> Result<(), BoxError> {
        let content = content.as_bytes();
        self.workspace.create(self.owner, path, content)?;
        self.learn(self.workspace.file(path)?, content);
        Ok(())
    }

    fn replace_own(&self, path: &str, content: &str) -> Result<(), BoxError> {
        let content = content.as_bytes();
        let file = self.workspace.writable(path)?;
        self.check_free(&file)?;
        self.workspace.replace_own(self.owner, path, content)?;
        self.learn(file, content);
        Ok(())
    }

    /// Finds out whether a file can be replaced by this agent.
    fn check(&self, path: &str) -> Result<PathBuf, BoxError> {
        let path = self.workspace.writable(path)?;
        let metadata = self.workspace.directory.symlink_metadata(&path);
        if !metadata.is_ok_and(|it| it.is_file()) {
            return Err("there is no such file: use create_file for a new one".into());
        }
        self.check_free(&path)?;
        let current = fingerprint(&self.workspace.directory.read(&path)?);
        match lock(&self.known).get(&path) {
            Some(known) if *known == current => Ok(path),
            Some(_) => Err(
                "this file changed since you read it: read it again from its start, \
                            then keep these changes in what you write"
                    .into(),
            ),
            None => Err("read this file from its start before you replace it".into()),
        }
    }

    /// Whether no other agent holds a file.
    fn check_free(&self, path: &Path) -> Result<(), BoxError> {
        let held = lock(&self.workspace.held);
        match held.get(path).filter(|hold| hold.is_by_other(self.id)) {
            Some(hold) => Err(self.workspace.refusal(hold)),
            None => Ok(()),
        }
    }

    /// Keeps a file for this agent until the human decides.
    fn hold(&self, path: PathBuf) -> Result<(), BoxError> {
        let mut held = lock(&self.workspace.held);
        // Others may have asked since it was checked.
        if let Some(hold) = held.get(&path).filter(|hold| hold.is_by_other(self.id)) {
            return Err(self.workspace.refusal(hold));
        }
        let hold = Hold {
            session: self.id,
            owner: self.owner,
            until: Instant::now() + MAX_HOLD,
        };
        held.insert(path, hold);
        Ok(())
    }

    fn release(&self, path: &str) {
        if let Ok(path) = self.workspace.file(path) {
            let mut held = lock(&self.workspace.held);
            if held.get(&path).is_some_and(|hold| hold.session == self.id) {
                held.remove(&path);
            }
        }
    }

    /// Replaces any file, as allowed by a human, unless it changed since.
    fn replace(&self, path: &str, content: &str) -> Result<(), BoxError> {
        let content = content.as_bytes();
        let _writing = lock(&self.workspace.writing);
        let file = self.check(path)?;
        self.workspace.replace(self.owner, &file, content)?;
        self.learn(file, content);
        Ok(())
    }
}

impl Hold {
    fn is_by_other(&self, session: Uuid) -> bool {
        self.session != session && self.until > Instant::now()
    }
}

/// A file or a folder of a [`Workspace`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Its name.
    pub name: String,
    /// Where it is in the workspace.
    pub path: String,
    /// In bytes. `None` for a folder.
    pub size: Option<u64>,
    /// When it last changed.
    pub modified: SystemTime,
    /// The agent that created it, if one did.
    pub owner: Option<Uuid>,
}

/// Files created by agents, by path.
pub(crate) type Created = BTreeMap<PathBuf, Origin>;

#[derive(Serialize, Deserialize)]
pub(crate) struct Origin {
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
            held: Arc::default(),
            names: Arc::default(),
        })
    }

    /// The skills of `owner` working on this directory.
    ///
    /// Files are remembered as created by their owner, which must thus stay the
    /// same after a restart.
    pub fn skills(&self, owner: Uuid) -> Vec<Box<dyn Skill>> {
        let session = Arc::new(Session {
            workspace: self.clone(),
            id: Uuid::new_v4(),
            owner,
            known: Mutex::default(),
        });
        vec![
            Box::new(ListFiles(self.clone())),
            Box::new(ReadFile(Arc::clone(&session))),
            Box::new(CreateFile(Arc::clone(&session))),
            Box::new(CreatePdf(self.clone(), owner)),
            Box::new(ReplaceOwnFile(Arc::clone(&session))),
            Box::new(ReplaceFile(session)),
        ]
    }

    /// Gives the name of an agent, for the others to know who holds a file.
    pub fn introduce(&self, owner: Uuid, name: &str) {
        lock(&self.names).insert(owner, name.into());
    }

    fn refusal(&self, hold: &Hold) -> BoxError {
        let names = lock(&self.names);
        let name = names.get(&hold.owner).map_or("another colleague", |it| it);
        format!(
            "{name} is changing this file, and waits for the approval of the human: you can read \
             it, but not change it for now. Try again later, or tell the human what you wait for"
        )
        .into()
    }

    /// Writes a path in a single way. Empty means the workspace itself.
    ///
    /// # Errors
    ///
    /// If it gets out of the workspace, is hidden or goes through a link.
    pub fn path(&self, path: &str) -> Result<String, BoxError> {
        Ok(readable(&self.relative(path)?))
    }

    /// What a folder holds, without hidden files nor links. Folders come first, by name.
    ///
    /// # Errors
    ///
    /// If it is not a folder, or can't be read.
    pub fn entries(&self, path: &str) -> Result<Vec<Entry>, BoxError> {
        let folder = self.relative(path)?;
        // Not knowing it must not hide the files.
        let created = self.created().unwrap_or_default();
        let mut entries = Vec::new();
        for entry in self.directory.read_dir(&folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            // It may be deleted meanwhile.
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if name.starts_with('.') || !(metadata.is_dir() || metadata.is_file()) {
                continue;
            }
            let path = folder.join(&name);
            entries.push(Entry {
                path: readable(&path),
                name,
                size: metadata.is_file().then(|| metadata.len()),
                modified: metadata.modified()?.into_std(),
                owner: created.get(&path).map(|origin| origin.owner),
            });
        }
        entries.sort_by_cached_key(|entry| (entry.size.is_some(), entry.name.to_lowercase()));
        Ok(entries)
    }

    pub(crate) fn list(&self, path: &str) -> Result<String, BoxError> {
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

    /// Reads a part of a file, from the character `start`: a text, or what a PDF, a Word or an
    /// Excel document says.
    fn read(&self, path: &str, start: usize) -> Result<String, BoxError> {
        let text = match is_document(&self.file(path)?) {
            true => self.shown(path, 0)?.text,
            false => self.text(path).map_err(|error| {
                let content = self.content(path).unwrap_or_default();
                match documents::is_image(&content) {
                    true => "this is an image: look at it with look_at_image".into(),
                    false => error,
                }
            })?,
        };
        Ok(part(&text, start))
    }

    fn text(&self, path: &str) -> Result<String, BoxError> {
        let text = documents::decode(&self.bytes(path, MAX_SIZE)?);
        let refused =
            "this is neither a text, nor a PDF, a Word, an Excel or a PowerPoint document";
        Ok(text.ok_or(refused)?)
    }

    /// The whole content of a file.
    ///
    /// # Errors
    ///
    /// If it does not exist, is hidden, or has more than 20 MiB.
    pub fn content(&self, path: &str) -> Result<Vec<u8>, BoxError> {
        self.bytes(path, MAX_BINARY_SIZE)
    }

    /// A PNG or JPEG image, prepared for a model.
    ///
    /// # Errors
    ///
    /// If it can't be read, or is not such an image.
    pub fn image(&self, path: &str) -> Result<documents::Image, BoxError> {
        documents::image(&self.content(path)?)
    }

    pub(crate) fn bytes(&self, path: &str, max: u64) -> Result<Vec<u8>, BoxError> {
        let path = self.file(path)?;
        // Checked before opening: opening a pipe would block.
        if !self.directory.metadata(&path)?.is_file() {
            return Err("this is not a file".into());
        }

        let mut bytes = Vec::new();
        self.directory
            .open(&path)?
            .take(max + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max {
            let max = max / (1024 * 1024);
            return Err(format!("the file is too big (more than {max} MiB)").into());
        }
        Ok(bytes)
    }

    /// Shows a file to someone who reviews it: a text, a PDF, a Word or an Excel document.
    /// Only the PDF files that agents made have images.
    ///
    /// # Errors
    ///
    /// Why it can't be shown.
    pub fn document(&self, path: &str) -> Result<Document, BoxError> {
        self.shown(path, MAX_PAGES)
    }

    /// The text of a PDF, a Word or an Excel document. `None` for any other file.
    pub(crate) fn document_text(&self, path: &str) -> Result<Option<String>, BoxError> {
        match is_document(&self.file(path)?) {
            true => Ok(Some(self.shown(path, 0)?.text)),
            false => Ok(None),
        }
    }

    /// Same as [`document`](Self::document), with at most `max_pages` images.
    fn shown(&self, path: &str, max_pages: usize) -> Result<Document, BoxError> {
        let file = self.file(path)?;
        let extract = match () {
            () if has_extension(&file, "docx") => Some(documents::docx as fn(&[u8]) -> _),
            () if has_extension(&file, "xlsx") => Some(documents::xlsx as _),
            () if has_extension(&file, "pptx") => Some(slides as _),
            () => None,
        };
        if let Some(extract) = extract {
            return Ok(Document {
                path: readable(&file),
                text: extract(&self.bytes(path, MAX_BINARY_SIZE)?)?,
                ..Document::default()
            });
        }
        if !is_pdf(&file) {
            let text = documents::decode(&self.bytes(path, MAX_SIZE)?);
            return Ok(Document {
                path: readable(&file),
                text: text
                    .ok_or("only texts, PDF, Word, Excel and PowerPoint files can be shown")?,
                ..Document::default()
            });
        }

        // Drawing a PDF needs its source: the one it was made from.
        let made = self.directory.metadata(&file)?.modified()?;
        let draft = draft_of(&file).filter(|draft| self.directory.exists(draft));
        let source = draft.unwrap_or_else(|| file.with_extension("typ"));
        let Ok(changed) = self.directory.metadata(&source) else {
            // It comes from elsewhere.
            return Ok(Document {
                path: readable(&file),
                text: documents::pdf(&self.bytes(path, MAX_BINARY_SIZE)?)?,
                ..Document::default()
            });
        };
        if changed.modified()? > made {
            return Err("its document changed since: use create_pdf again".into());
        }
        let shown = typeset::preview(Arc::new(self.clone()), &readable(&source), max_pages)?;
        Ok(Document {
            path: readable(&file),
            text: shown.text,
            pages: shown.pages,
            omitted: shown.omitted,
        })
    }

    /// Makes a PDF next to a document, and tells the agent about it.
    fn make_pdf(&self, owner: Uuid, path: &str) -> Result<String, BoxError> {
        let source = self.file(path)?;
        if source
            .extension()
            .is_none_or(|extension| extension != "typ")
        {
            return Err("this only makes a PDF from a .typ document: it can't check, review nor send a file".into());
        }
        let source = readable(&source);
        let made = typeset::pdf(Arc::new(self.clone()), &source)?;

        let path = readable(&pdf_of(Path::new(&source)));
        let is_new = match self.create(owner, &path, &made.content) {
            Err(_) if self.directory.exists(&path) => false,
            created => created.map(|()| true)?,
        };
        if !is_new {
            self.replace_own(owner, &path, &made.content).map_err(|_| {
                format!("{path} comes from someone else: give another name to your document")
            })?;
        }

        let mut report = format!("{path} is ready, with {} page(s)", made.pages);
        for warning in made.warnings {
            report.push_str(&format!("\nwarning: {warning}"));
        }
        Ok(report)
    }

    fn create(&self, owner: Uuid, path: &str, content: &[u8]) -> Result<(), BoxError> {
        let path = self.writable(path)?;
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut created = self.created()?;
        if let Some(parent) = path.parent() {
            self.directory.create_dir_all(parent)?;
        }

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = match self.directory.open_with(&path, &options) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                return self.already_there(owner, &path, content, created.get(&path));
            }
            opened => opened?,
        };
        let mut record = |created: &mut Created| -> Result<(), BoxError> {
            file.write_all(content)?;
            created.insert(path.clone(), Origin::new(owner, content));
            self.save_created(created)
        };
        record(&mut created).inspect_err(|_| {
            // Otherwise it could neither be created again, nor replaced by its owner.
            let _ = self.directory.remove_file(&path);
        })
    }

    /// Tells what to do instead of creating a file that exists. Nothing if it is already what
    /// its owner wants: agents may ask twice.
    fn already_there(
        &self,
        owner: Uuid,
        path: &Path,
        content: &[u8],
        origin: Option<&Origin>,
    ) -> Result<(), BoxError> {
        if self.directory.metadata(path)?.is_dir() {
            return Err("this is a directory: give the path of a file".into());
        }
        if origin.is_none_or(|origin| origin.owner != owner) {
            return Err(
                "it already exists, and you did not create it: read it, then either \
                        choose another name or use replace_file"
                    .into(),
            );
        }
        match self.directory.read(path)? == content {
            true => Ok(()),
            false => Err("you already created it: use replace_own_file to change it".into()),
        }
    }

    /// Replaces a file that was checked, while [`writing`](Self::writing) is held.
    fn replace(&self, owner: Uuid, path: &Path, content: &[u8]) -> Result<(), BoxError> {
        let mut created = self.created()?;
        self.write(path, content)?;

        // It does not become the owner of what it did not create.
        match created.get_mut(path) {
            Some(origin) if origin.owner == owner => {
                *origin = Origin::new(owner, content);
                self.save_created(&created)
            }
            _ => Ok(()),
        }
    }

    /// Replaces a file, only if its content was written by `owner`.
    fn replace_own(&self, owner: Uuid, path: &str, content: &[u8]) -> Result<(), BoxError> {
        let path = self.writable(path)?;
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
        *origin = Origin::new(owner, content);
        self.save_created(&created)
    }

    /// Same as [`file`](Self::file), for what agents can write.
    fn writable(&self, path: &str) -> Result<PathBuf, BoxError> {
        let path = self.file(path)?;
        if is_given(&path) {
            return Err(
                "only the human changes the resources of a project: write elsewhere".into(),
            );
        }
        if is_written(&path) {
            return Err("this part of a project is written by itself, from what is done".into());
        }
        Ok(path)
    }

    pub(crate) fn created(&self) -> Result<Created, BoxError> {
        match self.directory.read(CREATED) {
            Ok(json) => Ok(serde_json::from_slice(&json)
                .map_err(|error| format!("{CREATED} is damaged: {error}"))?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Created::new()),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn save_created(&self, created: &Created) -> Result<(), BoxError> {
        let json = serde_json::to_string_pretty(created)?;
        Ok(self.write(Path::new(CREATED), json.as_bytes())?)
    }

    /// Writes a file at once, so that its previous content can't be half lost.
    pub(crate) fn write(&self, path: &Path, content: &[u8]) -> io::Result<()> {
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
        if Path::new(path.trim()).components().count() > MAX_DEPTH {
            return Err(format!("the path has more than {MAX_DEPTH} folders").into());
        }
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
    pub(crate) fn file(&self, path: &str) -> Result<PathBuf, BoxError> {
        let path = self.relative(path)?;
        if path.file_name().is_none() {
            return Err("the path of the file is missing".into());
        }
        Ok(path)
    }
}

/// A path as agents write it.
pub(crate) fn readable(path: &Path) -> String {
    let names: Vec<_> = path
        .components()
        .filter(|component| matches!(component, Component::Normal(_)))
        .map(|name| name.as_os_str().to_string_lossy())
        .collect();
    names.join("/")
}

impl Files for Workspace {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.content(path).map_err(|error| error.to_string())
    }

    fn fonts(&self) -> Vec<Vec<u8>> {
        // Most workspaces have none.
        let Ok(entries) = self.directory.read_dir(FONTS) else {
            return Vec::new();
        };
        let mut paths: Vec<_> = entries
            .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
            .filter(|name| {
                let name = name.to_lowercase();
                [".ttf", ".otf", ".ttc"]
                    .iter()
                    .any(|kind| name.ends_with(kind))
            })
            .map(|name| format!("{FONTS}/{name}"))
            .collect();
        paths.sort();
        paths
            .iter()
            .filter_map(|path| self.content(path).ok())
            .collect()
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

    fn is_read_only(&self) -> bool {
        true
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        self.0.list(input)
    }
}

fn has_extension(path: &Path, expected: &str) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(expected))
}

/// The text of a PowerPoint document, slide after slide.
fn slides(content: &[u8]) -> Result<String, BoxError> {
    let slides = documents::pptx(content)?.into_iter().enumerate();
    let slides = slides.map(|(index, text)| format!("----\nSLIDE {}\n{text}\n", index + 1));
    Ok(slides.collect::<String>().trim().to_owned())
}

fn is_pdf(path: &Path) -> bool {
    has_extension(path, "pdf")
}

/// Whether [`Workspace::shown`] knows how to read it, although it is not a text.
fn is_document(path: &Path) -> bool {
    is_pdf(path)
        || ["docx", "xlsx", "pptx"]
            .iter()
            .any(|it| has_extension(path, it))
}

struct ReadFile(Arc<Session>);

impl Skill for ReadFile {
    fn name(&self) -> &str {
        "read_file"
    }

    fn description(&self) -> &str {
        "Reads a text file of the workspace, or the text of a PDF, of a Word (.docx) or \
         PowerPoint (.pptx) document, or of an Excel one (.xlsx: every sheet, with tabs between \
         the cells), without its layout nor its images. The input is its relative path. Long files are read \
         in parts: to read the next one, the input is the path again, then on a second line the \
         character that the output says to continue from."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn is_read_only(&self) -> bool {
        true
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        self.0.read(input)
    }
}

struct CreateFile(Arc<Session>);

impl Skill for CreateFile {
    fn name(&self) -> &str {
        "create_file"
    }

    fn description(&self) -> &str {
        "Creates a text file in the workspace, and its directories if needed. Fails if the file \
         exists: to change one that you created, use replace_own_file. The first line of the input is its relative path, the following ones its content. \
         Keep the files of each piece of work in their own directory."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let (path, content) = split(input);
        self.0.create(path, content)?;
        Ok("file created".into())
    }
}

struct CreatePdf(Workspace, Uuid);

impl Skill for CreatePdf {
    fn name(&self) -> &str {
        "create_pdf"
    }

    fn description(&self) -> &str {
        "Makes a PDF from a Typst document of the workspace, with the same name: next to it, or in \
         livrables/ if it is in travail/ in the folder of a project. \
         The input is the relative path of the .typ file, which you write before with create_file \
         and correct with replace_own_file. It can import other files of the workspace, such as \
         templates and images: a path that starts with / is relative to the workspace, others to \
         the document. Never change a template: import it, or copy it if it is made to be filled \
         in. Packages (@preview/...) can't be used. The fonts are Libertinus Serif, New Computer \
         Modern, DejaVu Sans Mono, and those in the directory \"fonts\". Use it again after each \
         correction: the PDF is replaced. If it fails, the output says what to correct and where. \
         The PDF still has to be checked before it is given to the human."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        self.0.make_pdf(self.1, input)
    }
}

struct ReplaceOwnFile(Arc<Session>);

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
        self.0.replace_own(path, content)?;
        Ok("file replaced".into())
    }
}

struct ReplaceFile(Arc<Session>);

impl Skill for ReplaceFile {
    fn name(&self) -> &str {
        "replace_file"
    }

    fn description(&self) -> &str {
        "Replaces the whole content of an existing text file of the workspace. The first line of \
         the input is its relative path, the following ones its new content. Read it before, and \
         keep what others wrote in it. Only one colleague at a time can change a file."
    }

    fn requires_approval(&self) -> bool {
        true
    }

    fn check(&self, input: &str) -> Result<(), BoxError> {
        self.0.hold(self.0.check(split(input).0)?)
    }

    fn abandon(&mut self, input: &str) {
        self.0.release(split(input).0);
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let (path, content) = split(input);
        let replaced = self.0.replace(path, content);
        self.0.release(path);
        replaced?;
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
        workspace: Workspace,
        skills: Vec<Box<dyn Skill>>,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("skills-test-{}", Uuid::new_v4()));
            let workspace = Workspace::open(root.join("workspace")).unwrap();
            let skills = workspace.skills(OWNER);
            fs::write(root.join("secret.txt"), "secret").unwrap();
            Self {
                root,
                workspace,
                skills,
            }
        }

        /// Opens the same workspace again, for this owner.
        fn restart(&mut self, owner: Uuid) {
            self.workspace = Workspace::open(self.path("")).unwrap();
            self.skills = self.workspace.skills(owner);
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
    fn images_are_not_read_as_texts() {
        let mut fixture = Fixture::new();
        // The start of any PNG image, then more than what a text can have.
        let mut image = b"\x89PNG\r\n\x1a\n".to_vec();
        image.resize(2 * 1024 * 1024, 0);
        fixture.write("a.png", image);
        let error = fixture.run("read_file", "a.png").unwrap_err();
        assert!(error.to_string().contains("look_at_image"), "{error}");
    }

    #[test]
    fn a_pdf_is_made_from_a_template_then_made_again() {
        let mut fixture = Fixture::new();
        fixture.write("template.typ", "#let report(body) = [= Report\n#body]");
        let text = "#import \"/template.typ\": report\n#show: report\n";
        let create = format!("sales/t1.typ\n{text}#totl");
        fixture.run("create_file", &create).unwrap();
        let error = fixture.run("create_pdf", "sales/t1.typ").unwrap_err();
        assert!(error.starts_with("sales/t1.typ:3:2: unknown variable: totl"));

        let correct = format!("sales/t1.typ\n{text}Total: 12");
        fixture.run("replace_own_file", &correct).unwrap();
        for _ in 0..2 {
            let report = fixture.run("create_pdf", " ./sales/t1.typ\n").unwrap();
            assert_eq!(report, "sales/t1.pdf is ready, with 1 page(s)");
        }
        let made = fs::read(fixture.path("sales/t1.pdf")).unwrap();
        assert!(made.starts_with(b"%PDF-"));
        let workspace = Workspace::open(fixture.path("")).unwrap();
        assert_eq!(workspace.content("sales/t1.pdf").unwrap(), made);
    }

    #[test]
    fn entries_tell_who_made_them() {
        let mut fixture = Fixture::new();
        fixture.run("create_file", "Reports/b.md\nHi").unwrap();
        fixture.write("a.csv", "Tea");
        fixture.write(".env", "secret");
        #[cfg(unix)]
        std::os::unix::fs::symlink(fixture.root.join("secret.txt"), fixture.path("z")).unwrap();
        let workspace = Workspace::open(fixture.path("")).unwrap();
        let listed = |path: &str| -> Vec<_> {
            let entries = workspace.entries(path).unwrap().into_iter();
            entries.map(|e| (e.path, e.size, e.owner)).collect()
        };
        let folder = ("Reports".to_owned(), None, None);
        assert_eq!(listed(""), [folder, ("a.csv".into(), Some(3), None)]);
        assert_eq!(
            listed("./Reports/"),
            [("Reports/b.md".into(), Some(2), Some(OWNER))]
        );
        assert_eq!(workspace.path("./Reports/").unwrap(), "Reports");
        assert!(workspace.entries("a.csv").is_err());
        assert!(workspace.entries("..").is_err());
    }

    #[test]
    fn a_pdf_is_shown_as_it_was_made() {
        let mut fixture = Fixture::new();
        let workspace = Workspace::open(fixture.path("")).unwrap();
        fixture.run("create_file", "a.typ\nTotal: 12").unwrap();
        let shown = |path: &str| workspace.document(path);
        assert!(shown("a.pdf").is_err());
        fixture.run("create_pdf", "a.typ").unwrap();
        let pdf = shown("./a.pdf").unwrap();
        assert_eq!(
            (pdf.path.as_str(), pdf.text.as_str()),
            ("a.pdf", "Total: 12")
        );
        assert_eq!(pdf.pages.len(), 1);
        // Its author can check it too, as any other file.
        assert_eq!(fixture.run("read_file", "a.pdf").unwrap(), "Total: 12");
        assert_eq!(fixture.run("read_file", "a.pdf\n7").unwrap(), "12");
        // Taken for a way to have it reviewed.
        let error = fixture.run("create_pdf", "a.pdf").unwrap_err();
        assert!(error.contains("can't check"), "{error}");

        fixture.run("replace_own_file", "a.typ\nTotal: 13").unwrap();
        assert!(
            shown("a.pdf")
                .unwrap_err()
                .to_string()
                .contains("create_pdf again")
        );
        let error = fixture.run("read_file", "a.pdf").unwrap_err();
        assert!(error.contains("create_pdf again"), "{error}");
        // One that comes from elsewhere is read too.
        std::fs::copy(fixture.path("a.pdf"), fixture.path("given.PDF")).unwrap();
        assert_eq!(fixture.run("read_file", "given.PDF").unwrap(), "Total: 12");
        fixture.write("other.pdf", "%PDF-");
        assert!(
            shown("other.pdf")
                .unwrap_err()
                .to_string()
                .contains("can't be read")
        );
        let text = shown("a.typ").unwrap();
        assert_eq!((text.text.as_str(), text.pages.len()), ("Total: 13", 0));
        assert!(shown("../a.typ").is_err());
    }

    #[test]
    fn a_pdf_never_replaces_the_one_of_someone_else() {
        let mut fixture = Fixture::new();
        fixture.write("a.typ", "Hi");
        fixture.write("a.pdf", "mine");
        let error = fixture.run("create_pdf", "a.typ").unwrap_err();
        assert!(error.contains("someone else"));
        assert_eq!(fs::read(fixture.path("a.pdf")).unwrap(), b"mine");
        assert!(fixture.run("create_pdf", "a.pdf").is_err());
    }

    #[test]
    fn a_document_can_not_read_out_of_the_workspace() {
        let mut fixture = Fixture::new();
        fixture.write(".env", "secret");
        for path in ["../secret.txt", "/../secret.txt", ".env"] {
            fixture.write("a.typ", format!("#read(\"{path}\")"));
            let error = fixture.run("create_pdf", "a.typ").unwrap_err();
            assert!(error.starts_with("a.typ:1:"), "{error}");
        }
        let workspace = Workspace::open(fixture.path("")).unwrap();
        assert!(workspace.content(".env").is_err());
        assert!(workspace.content("../secret.txt").is_err());
    }

    #[test]
    fn creating_an_existing_file_tells_what_to_do_instead() {
        let mut fixture = Fixture::new();
        let create = "projets/bilan/travail/bilan.typ\n= Bilan";
        fixture.run("create_file", create).unwrap();
        // Asked twice: nothing is wrong.
        fixture.run("create_file", create).unwrap();
        let changed = format!("{create} 2026");
        let error = fixture.run("create_file", &changed).unwrap_err();
        assert!(error.contains("replace_own_file"), "{error}");
        fixture.run("replace_own_file", &changed).unwrap();

        let error = fixture.run("create_file", "projets/bilan\nx").unwrap_err();
        assert!(error.contains("directory"), "{error}");
        fixture.restart(OTHER);
        let error = fixture.run("create_file", &changed).unwrap_err();
        assert!(error.contains("another name"), "{error}");
    }

    #[test]
    fn a_file_that_is_half_created_is_removed() {
        let mut fixture = Fixture::new();
        // The list of created files can't be replaced.
        fs::create_dir(fixture.path(".created_by_agents.json.tmp")).unwrap();
        fs::create_dir(fixture.path("..created_by_agents.json.tmp")).unwrap();
        assert!(fixture.run("create_file", "a.txt\nx").is_err());
        assert!(!fixture.path("a.txt").exists());
        fs::remove_dir(fixture.path("..created_by_agents.json.tmp")).unwrap();
        fixture.run("create_file", "a.txt\nx").unwrap();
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
        let error = fixture.run("create_file", "a.txt\nafter").unwrap_err();
        assert!(error.starts_with("it already exists"), "{error}");
        assert_eq!(fs::read_to_string(fixture.path("a.txt")).unwrap(), "before");
    }

    #[test]
    fn replacing_needs_an_existing_file_and_leaves_nothing_else() {
        let mut fixture = Fixture::new();
        assert!(fixture.run("replace_file", "a.txt\nafter").is_err());

        fixture.write("a.txt", "before");
        fixture.run("read_file", "a.txt").unwrap();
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
        let expected = "é".repeat(MAX_CHARS)
            + "\n[continues from character 3500: to read on, use the same first line again, then 3500 alone on the second line]";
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
        fixture.write("image.png", [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]);
        fixture.write("big.txt", vec![b'a'; MAX_SIZE as usize + 1]);
        fs::create_dir(fixture.path("directory")).unwrap();

        // As Excel saves a table in France.
        fixture.write("ventes.csv", b"Th\xe9;800");
        assert_eq!(fixture.run("read_file", "ventes.csv").unwrap(), "Thé;800");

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

    /// Two agents on the same files, as in the app.
    fn two(fixture: &Fixture) -> [Fixture; 2] {
        let workspace = Workspace::open(fixture.path("")).unwrap();
        workspace.introduce(OWNER, "Ada");
        [OWNER, OTHER].map(|owner| Fixture {
            root: fixture.root.join("none"),
            skills: workspace.skills(owner),
            workspace: workspace.clone(),
        })
    }

    fn ask(agent: &Fixture, input: &str) -> Result<(), String> {
        let skill = agent.skills.iter().find(|it| it.name() == "replace_file");
        skill
            .unwrap()
            .check(input)
            .map_err(|error| error.to_string())
    }

    #[test]
    fn nobody_loses_what_another_wrote() {
        let fixture = Fixture::new();
        fixture.write("list.md", "Tea");
        let [mut ada, mut bob] = two(&fixture);

        assert!(
            ask(&ada, "list.md\nTea, milk")
                .unwrap_err()
                .contains("read")
        );
        ada.run("read_file", "list.md").unwrap();
        bob.run("read_file", "list.md").unwrap();
        ask(&ada, "list.md\nTea, milk").unwrap();
        // Asking again is not being someone else.
        ask(&ada, "list.md\nTea, milk").unwrap();
        let refused = ask(&bob, "list.md\nTea, bread").unwrap_err();
        assert!(refused.starts_with("Ada is changing"), "{refused}");
        assert_eq!(bob.run("read_file", "list.md").unwrap(), "Tea");
        ada.run("replace_file", "list.md\nTea, milk").unwrap();

        // It is free, but not what he read.
        let refused = ask(&bob, "list.md\nTea, bread").unwrap_err();
        assert!(refused.contains("changed since"), "{refused}");
        assert!(bob.run("replace_file", "list.md\nTea, bread").is_err());
        bob.run("read_file", "list.md").unwrap();
        ask(&bob, "list.md\nTea, milk, bread").unwrap();
        // The human goes first, even between the request and the approval.
        fixture.write("list.md", "Coffee");
        let late = bob.run("replace_file", "list.md\nTea, milk, bread");
        assert!(late.unwrap_err().contains("changed since"));
        assert_eq!(
            fs::read_to_string(fixture.path("list.md")).unwrap(),
            "Coffee"
        );
    }

    #[test]
    fn files_are_free_again_once_nobody_needs_them() {
        let fixture = Fixture::new();
        let [mut ada, mut bob] = two(&fixture);
        bob.run("create_file", "list.md\nTea").unwrap();
        ada.run("read_file", "list.md").unwrap();

        ask(&ada, "list.md\nMilk").unwrap();
        let own = "list.md\nTea, bread";
        assert!(bob.run("replace_own_file", own).is_err());
        let skill = ada.skills.iter_mut().find(|it| it.name() == "replace_file");
        skill.unwrap().abandon("list.md\nMilk");
        bob.run("replace_own_file", own).unwrap();

        // The human does not answer.
        ada.run("read_file", "list.md").unwrap();
        ask(&ada, "list.md\nMilk").unwrap();
        assert!(ask(&bob, own).is_err());
        let expire = |agent: &Fixture| {
            let workspace = &agent.workspace;
            for hold in lock(&workspace.held).values_mut() {
                hold.until = Instant::now();
            }
        };
        expire(&ada);
        ask(&bob, own).unwrap();
        // The agent stops.
        drop(bob);
        ada.run("replace_file", "list.md\nMilk").unwrap();
    }

    #[test]
    fn parts_of_a_file_that_changed_are_not_the_whole_file() {
        let mut fixture = Fixture::new();
        let long = "a".repeat(MAX_CHARS + 1);
        fixture.write("a.txt", &long);
        fixture.run("read_file", "a.txt").unwrap();
        fixture.write("a.txt", format!("b{long}"));
        fixture
            .run("read_file", &format!("a.txt\n{MAX_CHARS}"))
            .unwrap();
        assert!(fixture.run("replace_file", "a.txt\nc").is_err());
    }
}
