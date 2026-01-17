use fs_err as fs;
use glob::glob;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use toml_edit::{Array, DocumentMut, Table, TableLike};

use crate::InheritError;

pub(crate) struct Workspace {
    /// Canonical, absolute path to the workspace root directory
    pub(crate) root_directory: PathBuf,
    /// Current workspace manifest
    pub(crate) manifest: DocumentMut,
    /// Current manifest of each member, using the absolute canonical paths as keys
    pub(crate) member_manifests: HashMap<String, DocumentMut>,
}

impl Workspace {
    pub(crate) fn from_manifest_path(
        path: &Path,
        exclude: &[PathBuf],
    ) -> Result<Self, InheritError> {
        let path = path.canonicalize()?;
        let content = fs::read_to_string(&path)?;
        let manifest: DocumentMut = content.parse()?;
        let root_directory = path.parent().expect("this is a canonical path");

        let Some(workspace) = manifest.get("workspace").and_then(|w| w.as_table()) else {
            return Err(InheritError::NotWorkspace);
        };

        if workspace.get("package").is_some_and(|p| !p.is_table()) {
            return Err(InheritError::CargoToml(
                "`workspace.package` (in `Cargo.toml`) should be a table".to_owned(),
            ));
        }

        let members = workspace_members(workspace, root_directory, exclude)?;

        let member_manifests: HashMap<String, DocumentMut> = members
            .into_iter()
            .map(|path| {
                let manifest_path = root_directory.join(&path).join("Cargo.toml");
                let manifest = fs::read_to_string(manifest_path)?;
                let manifest: DocumentMut = manifest.parse()?;
                Ok((path, manifest))
            })
            .collect::<Result<_, InheritError>>()?;

        Ok(Self {
            root_directory: root_directory.to_path_buf(),
            manifest,
            member_manifests,
        })
    }

    /// Gets a reference to the `workspace` table.
    pub(crate) fn workspace(&self) -> &Table {
        self.manifest["workspace"]
            .as_table()
            .expect("checked in constructor")
    }

    /// Gets a mutable reference to the `workspace` table.
    pub(crate) fn workspace_mut(&mut self) -> &mut Table {
        self.manifest["workspace"]
            .as_table_mut()
            .expect("checked in constructor")
    }

    /// Gets a mutable reference to the `workspace.package` table, initialising an empty one if it does not exist.
    pub(crate) fn package(&mut self) -> &mut Table {
        self.workspace_mut()
            .entry("package")
            .or_insert_with(toml_edit::table)
            .as_table_mut()
            .expect("checked in constructor")
    }

    /// Remap a relative path from a member to be relative to the workspace root
    pub(crate) fn remap_member_relative_path(&self, member: &str, path: &Path) -> PathBuf {
        let full_path = Path::new(member).join(path).canonicalize().unwrap();
        full_path
            .strip_prefix(&self.root_directory)
            .expect("all member paths will be within root directory")
            .to_path_buf()
    }

    /// Write the updated manifests back to disk
    pub(crate) fn write(self) -> Result<(), InheritError> {
        for (path, manifest) in self
            .member_manifests
            .iter()
            .map(|(p, d)| (Path::new(p), d))
            .chain([(self.root_directory.as_path(), &self.manifest)])
        {
            std::fs::write(path.join("Cargo.toml"), manifest.to_string())?;
        }
        Ok(())
    }
}

/// Extract all members from a workspace, expanding globs and returning an empty list if not present.
/// Excludes any workspace paths listed in `exclude`
/// # Errors
/// Errors on a malformed `workspace.members` entry
fn workspace_members(
    workspace: &Table,
    workspace_dir: &Path,
    exclude: &[PathBuf],
) -> Result<Vec<String>, InheritError> {
    let Some(members) = workspace.get("members") else {
        return Ok(Vec::new());
    };
    let Some(members) = members.as_array() else {
        return Err(InheritError::CargoToml(
            "`workspace.members` is not an array".to_owned(),
        ));
    };
    let mut expanded_members = Vec::with_capacity(members.len());
    for member in members.iter() {
        let Some(path) = member.as_str() else {
            return Err(InheritError::CargoToml(
                "all entries of `workspace.members` must be strings".to_owned(),
            ));
        };
        let pattern = format!("{}/{}", workspace_dir.display(), path);
        let paths = glob(&pattern).map_err(|e| {
            InheritError::CargoToml(format!(
                "parsing `workspace.members` glob pattern (`{pattern}`): {e}"
            ))
        })?;
        for path in paths {
            let path = path.map_err(glob::GlobError::into_error)?;
            if exclude.iter().all(|e| !path.ends_with(e)) {
                expanded_members.push(path.to_string_lossy().to_string());
            }
        }
    }
    Ok(expanded_members)
}

pub(crate) fn get_table<'table, T: TableLike>(
    table: &'table T,
    key: &str,
) -> Result<Option<&'table Table>, InheritError> {
    table
        .get(key)
        .map(|v| {
            v.as_table()
                .ok_or_else(|| InheritError::CargoToml(format!("expected `{key}` to be a table")))
        })
        .transpose()
}

pub(crate) fn get_array<'table, T: TableLike>(
    table: &'table T,
    key: &str,
) -> Result<Option<&'table Array>, InheritError> {
    table
        .get(key)
        .map(|v| {
            v.as_array()
                .ok_or_else(|| InheritError::CargoToml(format!("expected `{key}` to be an array")))
        })
        .transpose()
}

pub(crate) fn get_bool<T: TableLike>(table: &T, key: &str) -> Result<Option<bool>, InheritError> {
    table
        .get(key)
        .map(|v| {
            v.as_bool().ok_or_else(|| {
                InheritError::CargoToml(format!("expected `{key}` to be a boolean`"))
            })
        })
        .transpose()
}

pub(crate) fn get_string<'table, T: TableLike>(
    table: &'table T,
    key: &str,
) -> Result<Option<&'table str>, InheritError> {
    table
        .get(key)
        .map(|v| {
            v.as_str()
                .ok_or_else(|| InheritError::CargoToml(format!("expected `{key}` to be a string`")))
        })
        .transpose()
}

pub(crate) fn get_string_array<T: TableLike>(
    table: &T,
    key: &str,
) -> Result<Option<Vec<String>>, InheritError> {
    get_array(table, key)?
        .map(|arr| {
            arr.iter()
                .map(|v| {
                    v.as_str()
                        .ok_or_else(|| {
                            InheritError::CargoToml(format!(
                                "`{key}` should be an array of strings"
                            ))
                        })
                        .map(|s| s.to_owned())
                })
                .collect::<Result<Vec<String>, _>>()
        })
        .transpose()
}
