//! Operator writes to local tags of a project's saved repository. No checkout moves and no
//! remote is contacted; a remote copy of a tag is never changed.
use std::path::Path;

use forge_core::ForgeStore;

use super::git;
use super::repository_browser::{BrowseError, Tag, repository, resolve_commit};

/// Git's tag-name rules, plus refusing names that read as options.
fn valid_tag_name(root: &Path, name: &str) -> Result<(), BrowseError> {
    let checked = git::read(root, &["check-ref-format", &format!("refs/tags/{name}")]);
    if name.is_empty() || name.starts_with('-') || checked.is_err() {
        return Err(BrowseError::Refused(format!("{name} is not a valid tag name.")));
    }
    Ok(())
}

fn existing(root: &Path, name: &str) -> Option<String> {
    git::read(
        root,
        &["rev-parse", "--verify", "--quiet", &format!("refs/tags/{name}")],
    )
    .ok()
}

/// Tags the inspected commit; a non-blank message makes the tag annotated.
pub fn create_tag(
    store: &ForgeStore,
    prefix: &str,
    name: &str,
    commit: &str,
    message: Option<&str>,
) -> Result<Tag, BrowseError> {
    let root = repository(store, prefix)?;
    valid_tag_name(&root, name)?;
    if existing(&root, name).is_some() {
        return Err(BrowseError::Refused(format!(
            "A tag named {name} already exists. Nothing was tagged."
        )));
    }
    let commit = resolve_commit(&root, commit).map_err(BrowseError::Refused)?;
    let message = message.map(str::trim).filter(|m| !m.is_empty());
    let result = match message {
        Some(message) => git::write(&root, &["tag", "-a", "-m", message, "--end-of-options", name, &commit]),
        None => git::write(&root, &["tag", "--no-sign", "--end-of-options", name, &commit]),
    };
    result.map_err(BrowseError::Refused)?;
    Ok(Tag {
        name: name.into(),
        commit,
        annotated: message.is_some(),
    })
}

/// Deletes the local tag only; the same tag on any remote is unchanged.
pub fn delete_tag(store: &ForgeStore, prefix: &str, name: &str) -> Result<Tag, BrowseError> {
    let root = repository(store, prefix)?;
    valid_tag_name(&root, name)?;
    let Some(object) = existing(&root, name) else {
        return Err(BrowseError::Refused(format!("There is no local tag named {name}.")));
    };
    let commit = git::read(&root, &["rev-parse", &format!("{object}^{{commit}}")]).unwrap_or_default();
    let annotated = git::read(&root, &["cat-file", "-t", &object]).as_deref() == Ok("tag");
    git::write(&root, &["tag", "-d", "--end-of-options", name]).map_err(BrowseError::Refused)?;
    Ok(Tag {
        name: name.into(),
        commit,
        annotated,
    })
}
