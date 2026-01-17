use std::{
    collections::HashMap,
    fmt::Write,
    path::{Path, PathBuf},
};
use toml_edit::{Table, value};

use crate::{InheritError, utils::Workspace};

impl Workspace {
    fn inherit_key(&mut self, key: &str, ignore_missing: bool) -> Result<(), InheritError> {
        let workspace_value = self
            .package()
            .get(key)
            .and_then(|v| v.as_str())
            .map(|s| s.to_owned());

        let values_to_member = {
            let mut map: HashMap<String, Vec<String>> =
                HashMap::with_capacity(self.member_manifests.len() + 1);
            if let Some(workspace) = workspace_value {
                map.insert(workspace, vec!["(workspace)".to_owned()]);
            }
            for (name, manifest) in self.member_manifests.iter() {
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
                                .strip_prefix(&self.root_directory)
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
                self.workspace_mut().insert(key, value(inherited_value));

                for (member, manifest) in self.member_manifests.iter_mut() {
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
}

pub(crate) fn inherit(options: IneritPackageOptions) -> Result<(), InheritError> {
    let mut workspace =
        Workspace::from_manifest_path(Path::new("Cargo.toml"), &options.exclude_members)?;

    macro_rules! key {
        ($($key:ident),+ $(,)?) => {
            $(
                if options.$key {
                    workspace.inherit_key(
                        stringify!($key),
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

    workspace.write()?;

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
