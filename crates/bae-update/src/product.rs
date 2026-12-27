//! What is brought up to date: a program and where its releases are.

use crate::Version;

/// BAE, BAE-CLI and the packs have one each. (Owned, so that tests can have theirs.)
#[derive(Clone, Debug)]
pub struct Product {
    /// As its packages are named: `BAE`.
    pub name: String,
    /// The version that runs.
    pub version: Version,
    /// `https://github.com/<owner>/<repository>/releases`.
    pub releases: String,
    /// The package's file name for this system, with `{version}` in it.
    pub package: String,
    /// The folder in the package that the program is in, where it is in one.
    pub inside: Option<String>,
    /// The program's file name, without `.exe`.
    pub program: String,
    /// Whose signatures count.
    pub keys: Vec<[u8; 32]>,
}

/// (Another only in a program that was compiled to try it, see `keys.rs`.)
const RELEASES: &str = match option_env!("BAE_UPDATE_RELEASES") {
    Some(other) => other,
    None => "https://github.com/FELIXDAD/betterAfterEffects/releases",
};

impl Product {
    /// BAE with its window, as `version`.
    pub fn bae(version: &str) -> Self {
        let package = match cfg!(windows) {
            true => format!("BAE-{{version}}-{}-windows.zip", std::env::consts::ARCH),
            false => format!("BAE-{{version}}-{}-macos.dmg", std::env::consts::ARCH),
        };
        Product {
            name: "BAE".into(),
            version: Version::parse(version).unwrap_or(Version(0, 0, 0)),
            releases: RELEASES.into(),
            package,
            inside: None,
            program: "bae".into(),
            keys: crate::keys::releases(),
        }
    }

    pub(crate) fn package_of(&self, version: Version) -> String {
        self.package.replace("{version}", &version.to_string())
    }

    pub(crate) fn url_of(&self, version: Version, file: &str) -> String {
        format!("{}/download/v{version}/{file}", self.releases)
    }

    /// The page of a release, to read what is new and to download it by hand.
    pub fn page_of(&self, version: Option<Version>) -> String {
        match version {
            Some(version) => format!("{}/tag/v{version}", self.releases),
            None => format!("{}/latest", self.releases),
        }
    }
}
