use crate::dependencies::InheritDependencyOptions;
use crate::package::IneritPackageOptions;

pub mod dependencies;
pub mod package;
mod utils;

pub fn inherit_package(options: IneritPackageOptions) -> Result<(), InheritError> {
    package::inherit(options)
}

pub fn inherit_dependencies(options: InheritDependencyOptions) -> Result<(), InheritError> {
    dependencies::inherit(options)
}

#[derive(thiserror::Error, Debug)]
pub enum InheritError {
    #[error("IO error")]
    Io(#[from] std::io::Error),
    #[error("error parsing Cargo.toml")]
    TomlParsing(#[from] toml_edit::TomlError),
    #[error("malformed Cargo.toml: {0}")]
    CargoToml(String),
    #[error("the provided manifest does not contain a workspace")]
    NotWorkspace,
    #[error("crates have different values for `package.{key}`:\n{detail}")]
    KeysDiffer { key: String, detail: String },
    #[error(
        "unable to infer a value for `package.{key}`, as neither the workspace nor any members define it"
    )]
    NoKey { key: String },
}
