use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt::Display,
    path::{Path, PathBuf},
};

use toml_edit::{Array, InlineTable, Item, TableLike, Value};

use crate::{
    InheritError,
    utils::{Workspace, get_bool, get_string, get_string_array, get_table},
};

type DependencySet<'a> = BTreeMap<&'a str, Dependency>;

impl Workspace {
    /// Load the set of dependencies in the workspace manifest
    fn workspace_dependencies(&self) -> Result<DependencySet<'_>, InheritError> {
        Ok(get_table(self.workspace(), "dependencies")?
            .map(|deps| {
                deps.iter()
                    .map(|(key, item)| dependency_from_item::<true>(key, item).map(|d| (key, d)))
                    .collect::<Result<DependencySet, _>>()
            })
            .transpose()?
            .unwrap_or_default())
    }

    /// Load the set of dependencies in each of the member manifests.
    /// Relative path dependencies are remapped to the workspace root.
    fn member_dependencies(&self) -> Result<HashMap<String, DependencySet<'_>>, InheritError> {
        self.member_manifests
            .iter()
            .map(|(member_path, manifest)| {
                let deps = get_table(manifest.as_table(), "dependencies")?
                    .map(|deps| {
                        deps.iter()
                            .map(|(key, item)| {
                                let mut dep = dependency_from_item::<false>(key, item);
                                if let Ok(Dependency {
                                    dep_type: DependencyType::Path { path },
                                    ..
                                }) = &mut dep
                                    && path.is_relative()
                                {
                                    *path = self.remap_member_relative_path(member_path, path);
                                }
                                dep.map(|d| (key, d))
                            })
                            .collect::<Result<DependencySet, _>>()
                    })
                    .transpose()?
                    .unwrap_or_default();
                Ok((member_path.clone(), deps))
            })
            .collect()
    }

    fn insert_workspace_dependency(
        &mut self,
        name: &str,
        dep: Dependency,
    ) -> Result<(), InheritError> {
        self.workspace_mut()
            .entry("dependencies")
            .or_insert_with(toml_edit::table)
            .as_table_mut()
            .ok_or_else(|| {
                InheritError::CargoToml("`workspace.dependencies` should be a table".to_string())
            })?
            .insert(name, Item::Value(Value::InlineTable(dep.into())));

        Ok(())
    }

    fn insert_member_dependency(
        &mut self,
        member: &str,
        name: &str,
        dep: Dependency,
    ) -> Result<(), InheritError> {
        self.member_manifests
            .get_mut(member)
            .expect("accessing non-existent member")
            .entry("dependencies")
            .or_insert_with(toml_edit::table)
            .as_table_mut()
            .ok_or_else(|| {
                InheritError::CargoToml("`workspace.dependencies` should be a table".to_string())
            })?
            .insert(name, Item::Value(Value::InlineTable(dep.into())));

        Ok(())
    }
}

fn dependency_from_item<const WORKSPACE: bool>(
    key: &str,
    item: &Item,
) -> Result<Dependency, InheritError> {
    match item {
        Item::Value(value) => match value {
            Value::String(version) => Ok(Dependency {
                dep_type: DependencyType::Registry {
                    version: version.value().clone(),
                    registry: None,
                    package: None,
                },
                default_features: None,
                features: None,
                optional: None,
            }),
            Value::InlineTable(table) => dependency_from_table::<WORKSPACE, _>(table),
            _ => Err(InheritError::CargoToml(format!(
                "unsupported dependency format for `workspace.dependencies.{key}`: {value:?}"
            ))),
        },
        Item::Table(table) => dependency_from_table::<WORKSPACE, _>(table),
        _ => Err(InheritError::CargoToml(format!(
            "unsupported dependency format for `workspace.dependencies.{key}`"
        ))),
    }
}

fn dependency_from_table<const WORKSPACE: bool, T: TableLike>(
    table: &T,
) -> Result<Dependency, InheritError> {
    #[derive(Debug)]
    struct DependencyTable {
        version: Option<String>,
        package: Option<String>,
        registry: Option<String>,
        path: Option<String>,
        git: Option<String>,
        branch: Option<String>,
        tag: Option<String>,
        rev: Option<String>,
        workspace: Option<bool>,

        features: Option<Vec<String>>,
        optional: Option<bool>,
        default_features: Option<bool>,
    }

    macro_rules! get {
        (
            $(
                $key:ident $(=> $ty:ident)?
            ),+ $(,)?
        ) => {
            DependencyTable {
                $(
                    $key: get!(@ $key $(=> $ty)?)
                ),+
            }
        };

        (@ $key:ident => bool) => {
            get_bool(table, stringify!($key))?
        };
        (@ $key:ident => str_arr) => {
            get_string_array(table, stringify!($key))?
        };
        (@ $key:ident $(=> str)?) => {
            get_string(table, stringify!($key))?.map(str::to_owned)
        };
    }
    let table = get!(
        version, package, registry, path, git, branch, tag, rev,
        features => str_arr, optional => bool, default_features => bool, workspace => bool,
    );
    if WORKSPACE && table.optional.is_some() {
        return Err(InheritError::CargoToml(
            "`workspace.dependencies` may not define `optional`".to_owned(),
        ));
    }

    let dep_type = match table {
        DependencyTable {
            workspace: Some(true),
            ..
        } => Ok(DependencyType::Inherited),
        DependencyTable {
            git: Some(git),
            branch,
            tag,
            rev,
            package,
            ..
        } => Ok(DependencyType::Git {
            git,
            branch,
            tag,
            rev,
            package,
        }),
        DependencyTable {
            path: Some(path), ..
        } => Ok(DependencyType::Path {
            path: PathBuf::from(path),
        }),
        DependencyTable {
            version: Some(version),
            registry,
            package,
            ..
        } => Ok(DependencyType::Registry {
            version,
            registry,
            package,
        }),
        _ => Err(InheritError::CargoToml(
            "unsupported configuration".to_owned(),
        )),
    }?;

    Ok(Dependency {
        dep_type,
        default_features: table.default_features,
        features: table.features.map(|f| f.into_iter().collect()),
        optional: table.optional,
    })
}

pub(crate) fn inherit(options: InheritDependencyOptions) -> Result<(), InheritError> {
    let mut workspace =
        Workspace::from_manifest_path(Path::new("Cargo.toml"), &options.exclude_members)?;

    let workspace_deps = workspace.workspace_dependencies()?;
    let member_deps = workspace.member_dependencies()?;

    let mut dependencies: BTreeMap<String, DependencySources> = BTreeMap::new();
    for (name, dependency) in workspace_deps.into_iter() {
        dependencies.entry(name.to_owned()).or_default().workspace = Some(dependency);
    }
    for (member, set) in member_deps.into_iter() {
        for (name, dependency) in set.into_iter() {
            dependencies
                .entry(name.to_owned())
                .or_default()
                .members
                .insert(member.clone(), dependency);
        }
    }

    for (name, dep) in dependencies.into_iter() {
        match dep.merge(options.only_shared) {
            Ok(merged) => {
                workspace.insert_workspace_dependency(
                    &name,
                    merged.workspace.expect("`merge` always sets `workspace`"),
                )?;
                for (member_name, dep) in merged.members {
                    workspace.insert_member_dependency(&member_name, &name, dep)?;
                }
            }
            Err(e) => {
                if options.only_shared && matches!(e, MergeError::NotShared) {
                    // Explicitly requested, don't warn
                } else {
                    eprintln!("couldn't inherit `{name}`: {e}")
                }
            }
        }
    }

    workspace.write()?;

    Ok(())
}

/// All places where a particular dependency is requested from
#[derive(Debug, Default, Clone)]
struct DependencySources {
    workspace: Option<Dependency>,
    members: HashMap<String, Dependency>,
}

#[derive(Debug, thiserror::Error)]
enum MergeError {
    #[error("multiple sources for dependency:\n{0}")]
    MultipleSources(MultipleSourcesError),
    #[error("dependency is not shared")]
    NotShared,
}

/// Wrapper for a list of dependency sources to allow formatting
#[derive(Debug)]
struct MultipleSourcesError(Vec<DependencyType>);

impl Display for MultipleSourcesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut iter = self.0.iter().peekable();
        while let Some(next) = iter.next() {
            next.fmt(f)?;
            if iter.peek().is_some() {
                f.write_str(", ")?;
            }
        }

        Ok(())
    }
}

impl DependencySources {
    fn merge(&self, only_shared: bool) -> Result<Self, MergeError> {
        if only_shared && self.members.len() == 1 {
            return Err(MergeError::NotShared);
        }

        // Assuming all members (and optionally workspace) are of the same type,
        // factor out the common fields into the workspace version
        let mut members_iter = self.members.values();
        let Some(mut common) = members_iter.next().cloned() else {
            // No members, no work to do
            return Ok(self.clone());
        };
        // Track conflicting package sources for error reporting
        let mut multiple_sources = vec![common.dep_type.clone()];
        for dep in members_iter {
            if common.dep_type != dep.dep_type && !dep.dep_type.is_inherited() {
                multiple_sources.push(dep.dep_type.clone());
            } else {
                common.intersection(dep);
            }
        }
        if let Some(dep) = &self.workspace
            && common.dep_type != dep.dep_type
        {
            multiple_sources.push(dep.dep_type.clone());
        }

        if multiple_sources.len() == 1 {
            // `common` now contains the common features
            let mut workspace_source = common;
            workspace_source.optional = None;

            // Add in any features currently used in the workspace source
            if let Some(prev_workspace) = &self.workspace {
                workspace_source.union(prev_workspace);
                workspace_source.default_features = prev_workspace.default_features;
            }
            let mut member_sources = HashMap::new();
            // Remove any shared features from member sources
            for (dep, mut source) in self.members.clone().into_iter() {
                source.dep_type = DependencyType::Inherited;
                source.difference(&workspace_source);
                member_sources.insert(dep, source);
            }

            Ok(DependencySources {
                workspace: Some(workspace_source),
                members: member_sources,
            })
        } else {
            Err(MergeError::MultipleSources(MultipleSourcesError(
                multiple_sources,
            )))
        }
    }
}

#[derive(Debug, Clone)]
struct Dependency {
    dep_type: DependencyType,
    features: Option<HashSet<String>>,
    optional: Option<bool>,
    default_features: Option<bool>,
}

impl Dependency {
    /// Removes any features from `self` that are not in `other`
    fn intersection(&mut self, other: &Self) {
        match (&mut self.features, &other.features) {
            (None, None) => (),
            (None, Some(_)) => (),
            (Some(_), None) => self.features = None,
            (Some(slf), Some(oth)) => slf.retain(|f| oth.contains(f)),
        }
    }

    /// Adds all features in `other` to `self`
    fn union(&mut self, other: &Self) {
        match (&mut self.features, &other.features) {
            (None, None) => (),
            (None, Some(_)) => (),
            (Some(_), None) => (),
            (Some(slf), Some(oth)) => slf.extend(oth.iter().cloned()),
        }
    }

    /// Removes any features from `self` that are in `other`
    fn difference(&mut self, other: &Self) {
        match (&mut self.features, &other.features) {
            (None, None) => (),
            (None, Some(_)) => (),
            (Some(_), None) => (),
            (Some(slf), Some(oth)) => {
                for f in oth {
                    slf.remove(f);
                }
                if slf.is_empty() {
                    self.features = None;
                }
            }
        }
    }
}

impl From<Dependency> for InlineTable {
    fn from(val: Dependency) -> Self {
        let Dependency {
            dep_type,
            features,
            optional,
            default_features,
        } = val;
        let mut table = InlineTable::from(&dep_type);

        if let Some(features) = features {
            let arr = Array::from_iter(features);
            table.insert("features", arr.into());
        }

        if let Some(optional) = optional {
            table.insert("optional", optional.into());
        }
        if let Some(default_features) = default_features {
            table.insert("default_features", default_features.into());
        };
        table
    }
}

/// Which kind of dependency this is
#[derive(Debug, Clone, PartialEq, Eq)]
enum DependencyType {
    /// From a registry (e.g. crates.io)
    Registry {
        version: String,
        registry: Option<String>,
        package: Option<String>,
    },
    /// From a local path
    Path { path: PathBuf },
    /// From a Git repository
    Git {
        git: String,
        branch: Option<String>,
        tag: Option<String>,
        rev: Option<String>,
        package: Option<String>,
    },
    /// Inherited from the workspace
    Inherited,
}

impl From<&DependencyType> for InlineTable {
    fn from(dep_type: &DependencyType) -> Self {
        let mut table = InlineTable::new();
        macro_rules! insert {
            (opt $field:ident) => {
                if let Some($field) = $field {
                    insert!($field)
                }
            };
            ($field:ident) => {{
                table.insert(stringify!($field), $field.into());
            }};
        }

        match dep_type {
            DependencyType::Registry {
                version,
                registry,
                package,
            } => {
                insert!(version);
                insert!(opt registry);
                insert!(opt package);
            }
            DependencyType::Path { path } => {
                table.insert("path", path.to_string_lossy().to_string().into());
            }
            DependencyType::Git {
                git,
                branch,
                tag,
                rev,
                package,
            } => {
                insert!(git);
                insert!(opt branch);
                insert!(opt tag);
                insert!(opt rev);
                insert!(opt package);
            }
            DependencyType::Inherited => {
                table.insert("workspace", true.into());
            }
        }
        table
    }
}

impl Display for DependencyType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        InlineTable::from(self).fmt(f)
    }
}

impl DependencyType {
    fn is_inherited(&self) -> bool {
        matches!(self, DependencyType::Inherited)
    }
}

#[derive(Clone, Debug)]
pub struct InheritDependencyOptions {
    /// Workspace members to exclude from inheriting
    pub exclude_members: Vec<PathBuf>,
    /// Print a warning to stderr if a dependency can't be inherited
    pub print_warnings: bool,
    /// If set, will only inherit dependencies present in more than one member
    pub only_shared: bool,
}
