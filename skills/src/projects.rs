//! The folder of each project, in the [`Workspace`].
//!
//! ```text
//! projets/rapport-t1-3f2a/
//!   projet.md     what the project is about, written by the server
//!   sources/      copies of what was read, made by the server
//!   travail/      drafts
//!   livrables/    what is for the human
//! ```
//!
//! Agents can't write the first two: they tell what really happened.

use std::path::{Path, PathBuf};

use engine::review::Document;
use engine::{BoxError, Project};

use crate::files::{MAX_BINARY_SIZE, Workspace, readable};
use crate::text::split;

/// The folder that holds those of projects.
pub const PROJECTS: &str = "projets";
const SHEET: &str = "projet.md";
const SOURCES: &str = "sources";
const DRAFTS: &str = "travail";
const DELIVERABLES: &str = "livrables";
/// Longest part of the name of a folder that comes from the one of the project.
const MAX_SLUG: usize = 40;

/// The path of the folder of a project. It never changes, and is not shared even if
/// another project has nearly the same name.
pub fn folder(project: &Project) -> String {
    let mut slug = String::new();
    for character in project.name.to_lowercase().chars() {
        let plain = match character {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' | 'õ' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        };
        if plain.is_ascii_alphanumeric() {
            slug.push(plain);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(MAX_SLUG);
    let id = project.id.simple().to_string();
    format!("{PROJECTS}/{}-{}", slug.trim_end_matches('-'), &id[..8]).replace("/-", "/")
}

/// The parts of a path in the folder of a project: this folder, the directory in it, and
/// the rest.
fn parts(path: &Path) -> Option<(PathBuf, String, PathBuf)> {
    let path = PathBuf::from(readable(path));
    let mut names = path.components();
    let projects = names.next()?;
    if !projects.as_os_str().eq_ignore_ascii_case(PROJECTS) {
        return None;
    }
    let folder = Path::new(PROJECTS).join(names.next()?);
    let directory = names.next()?.as_os_str().to_string_lossy().to_lowercase();
    Some((folder, directory, names.as_path().into()))
}

/// Whether only the server writes this file.
pub(crate) fn is_reserved(path: &Path) -> bool {
    parts(path).is_some_and(|(_, directory, _)| directory == SHEET || directory == SOURCES)
}

/// Where the PDF of a document goes: next to it, unless it is a draft of a project.
pub(crate) fn pdf_of(source: &Path) -> PathBuf {
    let source = match parts(source) {
        Some((folder, directory, rest)) if directory == DRAFTS => {
            folder.join(DELIVERABLES).join(rest)
        }
        _ => source.into(),
    };
    source.with_extension("pdf")
}

/// The document that [`pdf_of`] would turn into this PDF, if it is a draft of a project.
pub(crate) fn draft_of(pdf: &Path) -> Option<PathBuf> {
    let (folder, directory, rest) = parts(pdf)?;
    let draft = folder.join(DRAFTS).join(rest).with_extension("typ");
    (directory == DELIVERABLES).then_some(draft)
}

impl Workspace {
    /// Copies in the folder of a project a file that an agent just read, unless it is
    /// already there. The input is the one of the skill that reads files.
    ///
    /// # Errors
    ///
    /// Any error from the file system.
    pub fn keep_source(&self, folder: &str, input: &str) -> Result<(), BoxError> {
        let path = readable(&self.file(split(input).0)?);
        if Path::new(&path).starts_with(folder) {
            return Ok(());
        }
        let content = self.bytes(&path, MAX_BINARY_SIZE)?;
        self.write_reserved(&format!("{folder}/{SOURCES}/{path}"), &content)
    }

    /// Shows a source of a project as it was when it was read, or as it is now if there is
    /// no copy.
    ///
    /// # Errors
    ///
    /// Why it can't be shown.
    pub fn source(&self, folder: &str, input: &str) -> Result<Document, BoxError> {
        let path = readable(&self.file(split(input).0)?);
        self.document(&format!("{folder}/{SOURCES}/{path}"))
            .or_else(|_| self.document(&path))
    }

    /// Writes what a project is about.
    ///
    /// # Errors
    ///
    /// Any error from the file system.
    pub fn write_sheet(&self, folder: &str, sheet: &str) -> Result<(), BoxError> {
        self.write_reserved(&format!("{folder}/{SHEET}"), sheet.as_bytes())
    }

    /// The paths of what a project made for the human, in its folder.
    pub fn deliverables(&self, folder: &str) -> Vec<String> {
        let directory = format!("{folder}/{DELIVERABLES}");
        // There may be none yet.
        let Ok(listed) = self.list(&directory) else {
            return Vec::new();
        };
        let names = listed.lines();
        names
            .filter(|name| !name.starts_with(['(', '[']))
            .map(|name| format!("{DELIVERABLES}/{name}"))
            .collect()
    }

    /// Deletes the folder of a project with all it holds, if there is one.
    ///
    /// # Errors
    ///
    /// Any error from the file system.
    pub fn delete_folder(&self, project: &Project) -> Result<(), BoxError> {
        let path = self.file(&folder(project))?;
        match self.directory.remove_dir_all(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn write_reserved(&self, path: &str, content: &[u8]) -> Result<(), BoxError> {
        let path = self.file(path)?;
        if self.directory.read(&path).is_ok_and(|old| old == content) {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            self.directory.create_dir_all(parent)?;
        }
        Ok(self.write(&path, content)?)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use uuid::Uuid;

    use super::*;

    #[test]
    fn folders_are_named_after_their_project() {
        let named = |name: &str| {
            let project = Project::new(name).unwrap();
            let id = project.id.simple().to_string();
            folder(&project).replace(&id[..8], "id")
        };
        assert_eq!(
            named("Synthèse : ventes T1 !"),
            "projets/synthese-ventes-t1-id"
        );
        assert_eq!(named("../日本"), "projets/id");
        assert!(named(&"long ".repeat(16)).len() < 60);
        let (one, other) = (Project::new("a").unwrap(), Project::new("A").unwrap());
        assert_ne!(folder(&one), folder(&other));

        // The number that tells apart those that had the same name leaves it as it was.
        for name in ["Été !".to_owned(), "long ".repeat(15), "日本".to_owned()] {
            let mut project = Project::new(&name).unwrap();
            let before = folder(&project);
            project.name.push_str(" ²");
            assert_eq!(folder(&project), before);
        }
    }

    #[test]
    fn folder_holds_what_was_read_and_made() {
        let root = std::env::temp_dir().join(format!("skills-test-{}", Uuid::new_v4()));
        let workspace = Workspace::open(&root).unwrap();
        let mut skills = workspace.skills(Uuid::from_u128(1));
        let mut run = |name: &str, input: String| {
            let skill = skills.iter_mut().find(|skill| skill.name() == name);
            let result = skill.unwrap().run(&input);
            result.map_err(|error| error.to_string())
        };
        let project = Project::new("Report").unwrap();
        let folder = folder(&project);
        fs::create_dir(root.join("sales")).unwrap();
        fs::write(root.join("sales/may.csv"), "Tea;800").unwrap();

        workspace
            .keep_source(&folder, "./sales/may.csv\n3500")
            .unwrap();
        fs::write(root.join("sales/may.csv"), "Tea;900").unwrap();
        let source = workspace.source(&folder, "sales/may.csv").unwrap();
        assert_eq!(source.text, "Tea;800");
        // A file of the project is not copied again.
        let copy = format!("{folder}/sources/sales/may.csv");
        workspace.keep_source(&folder, &copy).unwrap();
        assert!(!root.join(&folder).join("sources/projets").exists());

        workspace.write_sheet(&folder, "# Report").unwrap();
        for path in [
            copy,
            format!("{folder}/projet.md"),
            format!("{folder}/Sources/a"),
        ] {
            for skill in ["create_file", "replace_own_file", "replace_file"] {
                let error = run(skill, format!("{path}\nfalse")).unwrap_err();
                assert!(error.contains("by itself"), "{error}");
            }
        }

        assert!(workspace.deliverables(&folder).is_empty());
        let draft = format!("{folder}/travail/a.typ");
        run("create_file", format!("{draft}\nTotal")).unwrap();
        let made = run("create_pdf", draft).unwrap();
        let pdf = format!("{folder}/livrables/a.pdf");
        assert!(made.starts_with(&pdf), "{made}");
        assert_eq!(workspace.document(&pdf).unwrap().text, "Total");
        assert_eq!(workspace.deliverables(&folder), ["livrables/a.pdf"]);

        workspace.delete_folder(&project).unwrap();
        workspace.delete_folder(&project).unwrap();
        assert!(!root.join(&folder).exists() && root.join("sales/may.csv").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
