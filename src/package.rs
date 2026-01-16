use fs_err as fs;
use glob::glob;
use std::{
    collections::HashMap,
    fmt::Write,
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, Table, value};

use crate::InheritError;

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

fn inherit_key(
    key: &str,
    workspace: &mut Table,
    workspace_package: &Table,
    member_manifests: &mut HashMap<String, DocumentMut>,
    workspace_manifest_directory: &Path,
    ignore_missing: bool,
) -> Result<(), InheritError> {
    let workspace_value = workspace_package
        .get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_owned());

    let values_to_member = {
        let mut map: HashMap<String, Vec<String>> =
            HashMap::with_capacity(member_manifests.len() + 1);
        if let Some(workspace) = workspace_value {
            map.insert(workspace, vec!["(workspace)".to_owned()]);
        }
        for (name, manifest) in member_manifests.iter() {
            let Some(value) = manifest
                .get("package")
                .and_then(|p| p.get(key))
                .and_then(|v| v.as_str())
                .map(|s| s.to_owned())
            else {
                continue;
            };
            map.entry(value).or_default().push(name.clone());
        }
        map
    };

    match values_to_member.len() {
        0 if ignore_missing => Ok(()),
        0 => Err(InheritError::NoKey {
            key: key.to_string(),
        }),
        2.. => {
            // Different values present in workspace
            let mut detail = String::new();
            for (value, crates) in values_to_member {
                let crates = crates
                    .into_iter()
                    .map(|c| {
                        PathBuf::from(c)
                            .strip_prefix(&workspace_manifest_directory)
                            .expect("paths were constructed using this base")
                            .display()
                            .to_string()
                    })
                    .collect::<Vec<_>>();
                writeln!(detail, "{value}: {}", crates.join(", ")).unwrap();
            }
            // Remove last newline
            detail.pop();
            Err(InheritError::KeysDiffer {
                key: key.to_string(),
                detail,
            })
        }
        1 => {
            let inherited_value = values_to_member.keys().next().unwrap();
            workspace
                .entry("package")
                .or_insert_with(toml_edit::table)
                .as_table_mut()
                .ok_or_else(|| {
                    InheritError::CargoToml(format!(
                        "`workspace.package` (in `Cargo.toml`) should be a table"
                    ))
                })?
                .insert(key, value(inherited_value));

            for (member, manifest) in member_manifests.iter_mut() {
                let new_value = {
                    let mut table = Table::from_iter([("workspace", value(true))]);
                    table.set_dotted(true);
                    table.into()
                };

                manifest
                    .entry("package")
                    .or_insert_with(toml_edit::table)
                    .as_table_mut()
                    .ok_or_else(|| {
                        InheritError::CargoToml(format!(
                            "`package` (in `{member}/Cargo.toml`) should be a table"
                        ))
                    })?
                    .insert(key, new_value);
            }
            Ok(())
        }
    }
}

pub(crate) fn inherit(options: IneritPackageOptions) -> Result<(), InheritError> {
    let workspace_manifest_path = PathBuf::from("Cargo.toml").canonicalize()?;
    let workspace_manifest_content = fs::read_to_string(&workspace_manifest_path)?;
    let mut workspace_manifest: DocumentMut = workspace_manifest_content.parse()?;
    let workspace_manifest_directory = workspace_manifest_path
        .parent()
        .expect("this is a canonical path");
    let Some(workspace) = workspace_manifest
        .get_mut("workspace")
        .and_then(|w| w.as_table_mut())
    else {
        return Err(InheritError::NotWorkspace);
    };
    let workspace_package = workspace
        .get("package")
        .and_then(|p| p.as_table().cloned())
        .unwrap_or_default();
    let members = workspace_members(
        &workspace,
        workspace_manifest_directory,
        &options.exclude_members,
    )?;

    let mut member_manifests: HashMap<String, DocumentMut> = members
        .into_iter()
        .map(|path| {
            let manifest_path = workspace_manifest_directory.join(&path).join("Cargo.toml");
            let manifest = fs::read_to_string(manifest_path)?;
            let manifest: DocumentMut = manifest.parse()?;
            Ok((path, manifest))
        })
        .collect::<Result<_, InheritError>>()?;

    macro_rules! key {
        ($($key:ident),+ $(,)?) => {
            $(
                if options.$key {
                    inherit_key(
                        stringify!($key),
                        workspace,
                        &workspace_package,
                        &mut member_manifests,
                        &workspace_manifest_directory,
                        options.ignore_missing,
                    )?;
                }
            )+
        };
    }

    key!(
        authors,
        description,
        edition,
        homepage,
        keywords,
        license_file,
        readme,
        rust_version,
        categories,
        documentation,
        exclude,
        include,
        license,
        publish,
        repository,
        version,
    );

    for (path, manifest) in member_manifests
        .iter()
        .map(|(p, d)| (Path::new(p), d))
        .chain([(workspace_manifest_directory, &workspace_manifest)])
    {
        std::fs::write(path.join("Cargo.toml"), manifest.to_string())?;
    }

    Ok(())
}

#[derive(Clone, Debug)]
pub struct IneritPackageOptions {
    /// Workspace members to exclude from inheriting
    pub exclude_members: Vec<PathBuf>,
    /// If neither the workspace root nor any members define a key, we can't infer a value to use.
    /// If `ignore_missing` is set, these keys will be skipped; otherwise, an error will be raised.
    pub ignore_missing: bool,

    /// Inherit `authors`
    pub authors: bool,
    /// Inherit `description`
    pub description: bool,
    /// Inherit `edition`
    pub edition: bool,
    /// Inherit `homepage`
    pub homepage: bool,
    /// Inherit `keywords`
    pub keywords: bool,
    /// Inherit `license_file`
    pub license_file: bool,
    /// Inherit `readme`
    pub readme: bool,
    /// Inherit `rust-version`
    pub rust_version: bool,
    /// Inherit `categories`
    pub categories: bool,
    /// Inherit `documentation`
    pub documentation: bool,
    /// Inherit `exclude`
    pub exclude: bool,
    /// Inherit `include`
    pub include: bool,
    /// Inherit `license`
    pub license: bool,
    /// Inherit `publish`
    pub publish: bool,
    /// Inherit `repository`
    pub repository: bool,
    /// Inherit `version`
    pub version: bool,
}

impl Default for IneritPackageOptions {
    fn default() -> Self {
        Self {
            exclude_members: Vec::new(),
            ignore_missing: true,
            authors: true,
            description: true,
            edition: true,
            homepage: true,
            keywords: true,
            license_file: true,
            readme: true,
            rust_version: true,
            categories: true,
            documentation: true,
            exclude: true,
            include: true,
            license: true,
            publish: true,
            repository: true,
            version: true,
        }
    }
}
