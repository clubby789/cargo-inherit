use std::path::PathBuf;

use cargo_inherit::{dependencies::InheritDependencyOptions, package::IneritPackageOptions};
use clap::{Args, Parser};

#[derive(Parser, Debug)]
#[command(bin_name = "cargo")]
struct CargoCommand {
    #[command(subcommand)]
    command: Command,

    /// Workspace members to exclude from inheriting
    #[arg(long, short)]
    exclude: Vec<PathBuf>,
}

#[derive(Parser, Debug)]
enum Command {
    #[command(name = "package")]
    Package(InheritPackage),
    #[command(name = "dependencies")]
    Dependencies(InheritDependencies),
}

#[derive(Args, Debug)]
struct InheritPackage {
    /// Disable inheriting `authors`
    #[arg(long)]
    no_authors: bool,
    ///  Enable inheriting `description` (off by default)
    #[arg(long)]
    description: bool,
    /// Disable inheriting `description`
    #[arg(long, action = clap::ArgAction::SetTrue, overrides_with = "description")]
    no_description: (),
    /// Disable inheriting `edition`
    #[arg(long)]
    no_edition: bool,
    /// Disable inheriting `homepage`
    #[arg(long)]
    no_homepage: bool,
    /// Disable inheriting `keywords`
    #[arg(long)]
    no_keywords: bool,
    /// Disable inheriting `license_file`
    #[arg(long)]
    no_license_file: bool,
    /// Disable inheriting `readme`
    #[arg(long)]
    no_readme: bool,
    /// Disable inheriting `rust-version`
    #[arg(long)]
    no_rust_version: bool,
    /// Disable inheriting `categories`
    #[arg(long)]
    no_categories: bool,
    /// Disable inheriting `documentation`
    #[arg(long)]
    no_documentation: bool,
    /// Disable inheriting `exclude`
    #[arg(long)]
    no_exclude: bool,
    /// Disable inheriting `include`
    #[arg(long)]
    no_include: bool,
    /// Disable inheriting `license`
    #[arg(long)]
    no_license: bool,
    /// Disable inheriting `publish`
    #[arg(long)]
    no_publish: bool,
    /// Disable inheriting `repository`
    #[arg(long)]
    no_repository: bool,
    /// Disable inheriting `version`
    #[arg(long)]
    no_version: bool,
}

#[derive(Args, Debug)]
struct InheritDependencies {
    /// Only inherit dependencies present in more than one member
    #[arg(long)]
    only_shared: bool,
}

fn main() -> anyhow::Result<()> {
    let cmd = CargoCommand::parse();
    match cmd.command {
        Command::Package(options) => {
            let options = IneritPackageOptions {
                ignore_missing: true,
                exclude_members: cmd.exclude,
                authors: !options.no_authors,
                description: options.description,
                edition: !options.no_edition,
                homepage: !options.no_homepage,
                keywords: !options.no_keywords,
                license_file: !options.no_license_file,
                readme: !options.no_readme,
                rust_version: !options.no_rust_version,
                categories: !options.no_categories,
                documentation: !options.no_documentation,
                exclude: !options.no_exclude,
                include: !options.no_include,
                license: !options.no_license,
                publish: !options.no_publish,
                repository: !options.no_repository,
                version: !options.no_version,
            };
            cargo_inherit::inherit_package(options)?
        }
        Command::Dependencies(options) => {
            let options = InheritDependencyOptions {
                exclude_members: cmd.exclude,
                only_shared: options.only_shared,
                print_warnings: true,
            };
            cargo_inherit::inherit_dependencies(options)?
        }
    }

    Ok(())
}
