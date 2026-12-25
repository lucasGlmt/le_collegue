//! The workspace of the demonstration.

use std::collections::BTreeMap;

use jiff::{SignedDuration, Timestamp};
use protocol::{Activity, Folder, FolderEntry, HistoryPage, Member, Project, ProjectAction};
use uuid::Uuid;

use crate::Error;
use crate::demo::refused;

/// The bytes of any PDF file of the demonstration.
const REPORT: &[u8] = include_bytes!("../demo/bilan.pdf");

const PAGE: usize = 50;
const HOUR: i64 = 60;
const DAY: i64 = 24 * HOUR;

#[derive(Debug)]
pub(crate) struct Files {
    entries: Vec<FolderEntry>,
    /// What the human wrote, by path. The rest is made up.
    written: BTreeMap<String, Vec<u8>>,
    projects: Vec<(Project, Vec<Activity>)>,
}

/// How many minutes ago, who and what.
type Line<'a> = (i64, Option<(Uuid, &'a str)>, ProjectAction);

fn ago(minutes: i64) -> Timestamp {
    Timestamp::now() - SignedDuration::from_mins(minutes)
}

impl Default for Files {
    /// With a single file.
    fn default() -> Self {
        let mut files = Self::empty();
        files.add("ventes/bilan.pdf", 41_700, Timestamp::now(), None);
        files
    }
}

impl Files {
    fn empty() -> Self {
        Self {
            entries: Vec::new(),
            written: BTreeMap::new(),
            projects: Vec::new(),
        }
    }

    /// With files of each kind, made by these colleagues.
    pub(crate) fn new(ada: Uuid, marcel: Uuid, zoe: Uuid) -> Self {
        let mut files = Self::empty();
        let sales = files.project(
            "Bilan des ventes T4",
            "projets/bilan-des-ventes-t4-5f0c2a91",
        );
        let menu = files.project(
            "Refonte de la carte",
            "projets/refonte-de-la-carte-b81d7e34",
        );

        for (path, size, age, owner) in [
            ("{sales}/livrables/bilan-t4.pdf", 48_200, 35, Some(marcel)),
            ("{sales}/livrables/synthese.md", 1_840, 30, Some(ada)),
            ("{sales}/projet.md", 912, 30, None),
            ("{sales}/ressources/charte.pdf", 96_400, DAY + 45, None),
            ("{sales}/sources/ventes/decembre.csv", 2_310, 70, None),
            ("{sales}/sources/ventes/novembre.csv", 2_275, 70, None),
            ("{sales}/sources/ventes/octobre.csv", 2_190, 70, None),
            ("{sales}/travail/bilan-t4.typ", 6_430, 36, Some(marcel)),
            ("{menu}/projet.md", 640, 3 * DAY, None),
            ("{menu}/travail/idees.md", 3_120, 3 * DAY, Some(zoe)),
            ("modeles/facture.typ", 4_020, 40 * DAY, None),
            ("modeles/rapport.typ", 5_310, 40 * DAY, None),
            ("photos/terrasse.jpg", 3_480_000, 90 * DAY, None),
            ("ventes/bilan.pdf", 41_700, 5 * HOUR, Some(marcel)),
            ("ventes/decembre.csv", 2_310, DAY, None),
            ("ventes/novembre.csv", 2_275, 30 * DAY, None),
            ("ventes/octobre.csv", 2_190, 60 * DAY, None),
            ("actualites.md", 5_260, 50, Some(zoe)),
            ("Budget 2027.xlsx", 28_900, 2 * DAY, None),
            ("contrat-fournisseur.pdf", 182_000, 12 * DAY, None),
            ("reunion-jeudi.md", 1_120, 3 * HOUR, Some(ada)),
        ] {
            let path = path.replace("{sales}", &sales).replace("{menu}", &menu);
            files.add(&path, size, ago(age), owner);
        }
        files.sort();

        let used = |skill: &str, input: &str| ProjectAction::Used {
            skill: skill.into(),
            input: input.into(),
        };
        let marcel = Some((marcel, "Marcel"));
        let ada = Some((ada, "Ada"));
        let zoe = Some((zoe, "Zoé"));
        let step = |title: &str| ProjectAction::StepFinished {
            title: title.into(),
        };
        let pdf = "projets/bilan-des-ventes-t4-5f0c2a91/livrables/bilan-t4.pdf";
        files.log(0, &[
            (DAY + 40, None, ProjectAction::Requested {
                text: "Prépare le bilan des ventes du quatrième trimestre en PDF, avec une courte analyse.".into(),
            }),
            (DAY + 40, marcel, ProjectAction::Joined),
            (DAY + 39, marcel, ProjectAction::Planned {
                steps: vec!["Lire les ventes".into(), "Rédiger le bilan".into(), "Vérifier".into()],
            }),
            (DAY + 38, marcel, used("read_file", "ventes/octobre.csv")),
            (DAY + 38, marcel, used("read_file", "ventes/novembre.csv")),
            (DAY + 37, marcel, ProjectAction::Asked {
                question: "Il manque les chiffres de décembre. Faut-il les attendre ?".into(),
            }),
            (75, None, ProjectAction::Answered {
                question: "Il manque les chiffres de décembre. Faut-il les attendre ?".into(),
                answer: "Ils viennent d'arriver dans le dossier ventes.".into(),
            }),
            (70, marcel, used("read_file", "ventes/decembre.csv")),
            (69, marcel, step("Lire les ventes")),
            (62, marcel, used("create_pdf", "projets/bilan-des-ventes-t4-5f0c2a91/travail/bilan-t4.typ")),
            (60, marcel, ProjectAction::SentToReview { files: vec![pdf.into()] }),
            (59, marcel, ProjectAction::Reviewed {
                problems: vec!["« Le Thé progresse chaque mois » : les ventes baissent en novembre.".into()],
            }),
            (36, marcel, used("replace_own_file", "projets/bilan-des-ventes-t4-5f0c2a91/travail/bilan-t4.typ")),
            (35, marcel, ProjectAction::SentToReview { files: vec![pdf.into()] }),
            (34, marcel, ProjectAction::Reviewed { problems: Vec::new() }),
            (33, marcel, ProjectAction::Said { text: "Le bilan du quatrième trimestre est prêt.".into() }),
            (32, ada, ProjectAction::Joined),
            (30, ada, used("create_file", "projets/bilan-des-ventes-t4-5f0c2a91/livrables/synthese.md")),
        ]);
        files.log(
            1,
            &[
                (
                    3 * DAY + 5,
                    None,
                    ProjectAction::Requested {
                        text: "Propose des idées pour la carte du printemps.".into(),
                    },
                ),
                (3 * DAY + 5, zoe, ProjectAction::Joined),
                (
                    3 * DAY,
                    zoe,
                    used(
                        "create_file",
                        "projets/refonte-de-la-carte-b81d7e34/travail/idees.md",
                    ),
                ),
                (
                    3 * DAY,
                    zoe,
                    ProjectAction::Noted {
                        text:
                            "Trois plats de saison plutôt que cinq, pour garder des achats simples."
                                .into(),
                    },
                ),
            ],
        );
        files
    }

    /// Returns the path of its folder.
    fn project(&mut self, name: &str, folder: &str) -> String {
        let project = Project {
            id: Uuid::new_v4(),
            name: name.into(),
            folder: Some(folder.into()),
            created_at: Timestamp::now(),
            updated_at: Timestamp::now(),
            history_len: 0,
        };
        self.projects.push((project, Vec::new()));
        folder.into()
    }

    /// Adds a file and the folders that lead to it.
    fn add(&mut self, path: &str, size: u64, at: Timestamp, owner: Option<Uuid>) {
        for (end, _) in path.match_indices('/') {
            let folder = &path[..end];
            match self.entries.iter_mut().find(|entry| entry.path == folder) {
                Some(folder) => folder.modified_at = folder.modified_at.max(at),
                None => self.entries.push(entry(folder, None, at, None)),
            }
        }
        self.entries.push(entry(path, Some(size), at, owner));
    }

    fn log(&mut self, project: usize, lines: &[Line<'_>]) {
        let (project, history) = &mut self.projects[project];
        let mission = Uuid::new_v4();
        history.extend(lines.iter().enumerate().map(|(position, line)| {
            let (age, author, action) = line;
            Activity {
                position,
                at: ago(*age),
                mission,
                author: author.map(|(id, name)| Member {
                    id,
                    name: name.into(),
                }),
                action: action.clone(),
            }
        }));
        project.history_len = history.len();
        project.created_at = history[0].at;
        project.updated_at = history[history.len() - 1].at;
    }

    pub(crate) fn content(&self, path: &str) -> Option<Vec<u8>> {
        let mut entries = self.entries.iter();
        let file = entries.find(|entry| entry.path == path && entry.size.is_some())?;
        if let Some(content) = self.written.get(path) {
            return Some(content.clone());
        }
        Some(match file.name.ends_with(".pdf") {
            true => REPORT.into(),
            false => file.name.clone().into_bytes(),
        })
    }

    pub(crate) fn folder(&self, path: &str) -> Option<Folder> {
        let is_known = |entry: &FolderEntry| entry.path == path && entry.size.is_none();
        let mut owners = self.projects.iter();
        // The folder of a project has nothing until it is used.
        let is_project = owners.any(|(project, _)| project.folder.as_deref() == Some(path));
        if !is_project && !path.is_empty() && !self.entries.iter().any(is_known) {
            return None;
        }
        let projects = self.projects.iter().map(|(project, _)| project);
        let project = projects.clone().find(|project| {
            let folder = project.folder.as_deref().unwrap_or_default();
            path == folder || path.starts_with(&format!("{folder}/"))
        });
        let entries = self.entries.iter().filter(|entry| {
            let parent = entry.path.rsplit_once('/').map_or("", |(parent, _)| parent);
            parent == path && entry.path != "projets"
        });
        Some(Folder {
            path: path.into(),
            project: project.cloned(),
            projects: match path {
                "" => projects.cloned().collect(),
                _ => Vec::new(),
            },
            entries: entries.cloned().collect(),
            omitted: 0,
        })
    }

    pub(crate) fn projects(&self) -> Vec<Project> {
        let projects = self.projects.iter();
        projects.map(|(project, _)| project.clone()).collect()
    }

    fn check_name(&self, name: &str, id: Option<Uuid>) -> Result<String, Error> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err(refused("invalid_project", "invalid name"));
        }
        let is_same = |known: &str| known.to_lowercase() == name.to_lowercase();
        let mut projects = self.projects.iter().map(|(project, _)| project);
        if projects.any(|project| is_same(&project.name) && Some(project.id) != id) {
            return Err(refused("name_taken", "another project has this name"));
        }
        Ok(name.into())
    }

    pub(crate) fn create_project(&mut self, name: &str) -> Result<Project, Error> {
        let name = self.check_name(name, None)?;
        self.project(&name, "");
        let (mut created, history) = self.projects.pop().expect("it was just added");
        created.folder = Some(new_folder(&created));
        self.projects.insert(0, (created, history));
        Ok(self.projects[0].0.clone())
    }

    pub(crate) fn rename_project(&mut self, id: Uuid, name: &str) -> Result<Project, Error> {
        let name = self.check_name(name, Some(id))?;
        let mut projects = self.projects.iter_mut().map(|(project, _)| project);
        let project = projects.find(|project| project.id == id);
        let project = project.ok_or_else(|| refused("unknown_project", "unknown project"))?;
        project.name = name;
        // As the real ones, its folder is only made, with the name of then, once it is used.
        let is_used = |folder: &String| self.entries.iter().any(|it| it.path == *folder);
        if !project.folder.as_ref().is_some_and(is_used) {
            project.folder = Some(new_folder(project));
        }
        Ok(project.clone())
    }

    pub(crate) fn delete_project(&mut self, id: Uuid, with_files: bool) -> Result<(), Error> {
        let index = self
            .projects
            .iter()
            .position(|(project, _)| project.id == id);
        let index = index.ok_or_else(|| refused("unknown_project", "unknown project"))?;
        let (project, _) = self.projects.remove(index);
        if let Some(folder) = project.folder.filter(|_| with_files) {
            self.entries.retain(|entry| !is_in(&entry.path, &folder));
        }
        Ok(())
    }

    fn check_free(&self, path: &str) -> Result<(), Error> {
        let mut projects = self.projects.iter();
        if path == "projets" || projects.any(|(project, _)| project.folder.as_deref() == Some(path))
        {
            return Err(refused("file_reserved", "it belongs to a project"));
        }
        Ok(())
    }

    fn check_path(&self, path: &str) -> Result<(), Error> {
        let mut names = path.split('/');
        match names.any(|name| name.is_empty() || name.starts_with('.')) {
            true => Err(refused("invalid_file", "invalid path")),
            false => Ok(()),
        }
    }

    fn find(&self, path: &str) -> Option<&FolderEntry> {
        self.entries.iter().find(|entry| entry.path == path)
    }

    pub(crate) fn save(&mut self, path: &str, content: &[u8], replace: bool) -> Result<(), Error> {
        self.check_path(path)?;
        if content.len() > protocol::MAX_FILE {
            return Err(refused("file_too_big", "the file is too big"));
        }
        if let Some(known) = self.find(path) {
            if !replace || known.size.is_none() {
                return Err(refused("file_exists", "it already exists"));
            }
            self.entries.retain(|entry| entry.path != path);
        }
        self.add(path, content.len() as u64, Timestamp::now(), None);
        self.written.insert(path.into(), content.into());
        self.sort();
        Ok(())
    }

    pub(crate) fn create_folder(&mut self, path: &str) -> Result<(), Error> {
        self.check_path(path)?;
        if self.find(path).is_some() {
            return Err(refused("file_exists", "it already exists"));
        }
        // Adds those that lead to it.
        self.add(&format!("{path}/new"), 0, Timestamp::now(), None);
        self.entries.pop();
        self.sort();
        Ok(())
    }

    pub(crate) fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.check_free(from)?;
        self.check_path(to)?;
        if self.find(from).is_none() {
            return Err(refused("unknown_file", "it does not exist"));
        }
        if self.find(to).is_some() {
            return Err(refused("file_exists", "it already exists"));
        }
        if let Some((folder, _)) = to.rsplit_once('/')
            && self.find(folder).is_none()
        {
            self.create_folder(folder)?;
        }
        let moved = |path: &str| format!("{to}{}", &path[from.len()..]);
        for entry in &mut self.entries {
            if is_in(&entry.path, from) {
                entry.path = moved(&entry.path);
                entry.name = entry.path.rsplit('/').next().unwrap_or_default().into();
            }
        }
        let written = std::mem::take(&mut self.written).into_iter();
        self.written = written
            .map(|(path, content)| match is_in(&path, from) {
                true => (moved(&path), content),
                false => (path, content),
            })
            .collect();
        self.sort();
        Ok(())
    }

    pub(crate) fn delete(&mut self, path: &str) -> Result<(), Error> {
        self.check_free(path)?;
        if self.find(path).is_none() {
            return Err(refused("unknown_file", "it does not exist"));
        }
        self.entries.retain(|entry| !is_in(&entry.path, path));
        self.written.retain(|written, _| !is_in(written, path));
        Ok(())
    }

    /// Folders first, by name.
    fn sort(&mut self) {
        self.entries
            .sort_by_cached_key(|entry| (entry.size.is_some(), entry.name.to_lowercase()));
    }

    pub(crate) fn history(&self, id: Uuid, from: usize) -> Option<HistoryPage> {
        let (_, history) = self.projects.iter().find(|(project, _)| project.id == id)?;
        let next = from + PAGE;
        Some(HistoryPage {
            activities: history.iter().skip(from).take(PAGE).cloned().collect(),
            next: (next < history.len()).then_some(next),
        })
    }
}

/// Whether a path is this one, or inside it.
fn new_folder(project: &Project) -> String {
    let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
    let name: String = project.name.to_lowercase().chars().map(plain).collect();
    let id = project.id.simple().to_string();
    format!("projets/{name}-{}", &id[..8])
}

fn is_in(path: &str, folder: &str) -> bool {
    let rest = path.strip_prefix(folder);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn entry(path: &str, size: Option<u64>, at: Timestamp, owner: Option<Uuid>) -> FolderEntry {
    FolderEntry {
        name: path.rsplit('/').next().unwrap_or(path).into(),
        path: path.into(),
        size,
        modified_at: at,
        colleague_id: owner,
    }
}
