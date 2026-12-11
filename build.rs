//! Link the prebuilt cadlib native library.
//!
//! The library is linked **by name** (no hardcoded path) so this crate stays
//! relocatable. Install `libcadlib.so` to a system location (e.g. `/usr/local/lib` + `ldconfig`)
//! or point the linker at a custom directory via `CADLIB_LIB_DIR` (the analogue
//! of cgo's `CGO_LDFLAGS=-L<dir>`). See <https://github.com/SimScaleGmbH/simscale-rust-cadlib#install>.
//!
//! On Linux, the `download` feature instead fetches the release's static
//! library into `OUT_DIR`, checked against the release's `SHA256SUMS` shipped
//! with the crate, and links it into the consumer's binaries: nothing to
//! install or ship.

use std::{
    env,
    path::{Path, PathBuf},
};

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    // -lm/-ldl/-lpthread are ELF/Linux-only; on macOS and Windows the C runtime
    // provides those symbols.
    if target_os == "linux" {
        for lib in ["m", "dl", "pthread"] {
            println!("cargo:rustc-link-lib=dylib={lib}");
        }
    }

    println!("cargo:rerun-if-env-changed=CADLIB_LIB_DIR");
    let lib_dir = env::var_os("CADLIB_LIB_DIR").map(PathBuf::from);
    #[cfg(feature = "download")]
    if lib_dir.is_none() {
        if let Some(dir) = download::static_lib_dir(&target_os) {
            println!("cargo:rustc-link-search=native={}", dir.display());
            println!("cargo:rustc-link-lib=static=cadlib");
            return;
        }
    }
    println!("cargo:rustc-link-lib=dylib=cadlib");
    if let Some(dir) = &lib_dir {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }

    warn_if_lib_missing(&target_os, lib_dir);
}

#[cfg(feature = "download")]
mod download {
    use std::{
        env, fs,
        path::{Path, PathBuf},
    };

    use sha2::{Digest, Sha256};

    /// The tarball is about 25 MB; the limit only guards against a runaway response.
    const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

    /// Downloads the static library of this crate's release into `OUT_DIR`
    /// and returns its lib directory, or `None` on docs.rs.
    ///
    /// # Panics
    ///
    /// On any failure: the caller asked for the download.
    pub(crate) fn static_lib_dir(target_os: &str) -> Option<PathBuf> {
        // docs.rs builds without network access and never links.
        if env::var_os("DOCS_RS").is_some() {
            return None;
        }
        // The static library is built against glibc; musl targets cannot link it.
        let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
        assert!(
            target_os == "linux" && target_env == "gnu",
            "the download feature supports Linux with glibc only, not {target_os} ({target_env}); \
             install the native library with the install script instead"
        );
        Some(fetch())
    }

    fn fetch() -> PathBuf {
        let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
        let tarball = format!("cadlib-static-linux-{arch}.tar.gz");
        let expected = expected_sha256(&tarball);

        // Keyed by digest: a directory is unpacked only after its digest matched.
        let out_dir = out_dir().join(format!("cadlib-{expected}"));
        let lib_dir = out_dir.join("lib");
        if lib_dir.join("libcadlib.a").is_file() {
            return lib_dir;
        }

        println!("cargo:rerun-if-env-changed=CADLIB_DOWNLOAD_BASE");
        let base = env::var("CADLIB_DOWNLOAD_BASE")
            .unwrap_or_else(|_| format!("{}/releases/download", env!("CARGO_PKG_REPOSITORY")));
        let url = format!("{base}/v{}/{tarball}", env!("CARGO_PKG_VERSION"));

        let archive = ureq::get(&url)
            .call()
            .and_then(|mut response| {
                response
                    .body_mut()
                    .with_config()
                    .limit(MAX_DOWNLOAD_BYTES)
                    .read_to_vec()
            })
            .unwrap_or_else(|e| panic!("cannot download {url}: {e}"));
        let actual = format!("{:x}", Sha256::digest(&archive));
        assert!(
            actual == expected,
            "checksum mismatch for {url}: expected {expected}, got {actual}"
        );

        // Unpack beside it and rename, so an interrupted build leaves no partial library.
        let unpack_dir = out_dir.with_extension("partial");
        if unpack_dir.exists() {
            fs::remove_dir_all(&unpack_dir).expect("remove a partial cadlib unpack");
        }
        tar::Archive::new(flate2::read::GzDecoder::new(archive.as_slice()))
            .unpack(&unpack_dir)
            .unwrap_or_else(|e| panic!("cannot unpack {url}: {e}"));
        fs::rename(&unpack_dir, &out_dir).expect("move the unpacked cadlib into place");
        lib_dir
    }

    /// The digest of `tarball` in the release's `SHA256SUMS`, shipped with the crate.
    fn expected_sha256(tarball: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("SHA256SUMS");
        println!("cargo:rerun-if-changed={}", path.display());
        let sums = fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "the download feature needs {}, which the released crate ships ({e}); set CADLIB_LIB_DIR instead",
                path.display()
            )
        });
        sums.lines()
            .find_map(|line| {
                line.split_once("  ")
                    .filter(|(_, file)| *file == tarball)
                    .map(|(digest, _)| digest.to_owned())
            })
            .unwrap_or_else(|| {
                panic!("no prebuilt cadlib for this target: {tarball} is not in SHA256SUMS")
            })
    }

    fn out_dir() -> PathBuf {
        PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"))
    }
}

/// Warns without failing when the native lib is in none of the linker's
/// usual places. Not an error: `cargo check`, `cargo publish`'s verify
/// build and docs.rs run this script without the lib.
fn warn_if_lib_missing(target_os: &str, lib_dir: Option<PathBuf>) {
    let (file, search_var, defaults): (&str, &str, &[&str]) = match target_os {
        "linux" => (
            "libcadlib.so",
            "LIBRARY_PATH",
            &["/usr/local/lib", "/usr/lib", "/lib", "/usr/lib64", "/lib64"],
        ),
        "macos" => (
            "libcadlib.dylib",
            "LIBRARY_PATH",
            &["/usr/local/lib", "/opt/homebrew/lib"],
        ),
        // MSVC links against the import lib, searched along LIB.
        "windows" => ("cadlib.lib", "LIB", &[]),
        _ => return,
    };
    println!("cargo:rerun-if-env-changed={search_var}");

    let mut dirs: Vec<PathBuf> = lib_dir.into_iter().collect();
    if let Some(paths) = env::var_os(search_var) {
        dirs.extend(env::split_paths(&paths));
    }
    dirs.extend(defaults.iter().map(PathBuf::from));
    if target_os == "linux" {
        if let Ok(arch) = env::var("CARGO_CFG_TARGET_ARCH") {
            dirs.push(Path::new("/usr/lib").join(format!("{arch}-linux-gnu")));
        }
    }
    if dirs.iter().any(|dir| dir.join(file).is_file()) {
        return;
    }

    let version = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let script = if target_os == "windows" {
        "install-cadlib.ps1"
    } else {
        "install-cadlib.sh"
    };
    println!(
        "cargo:warning=native {file} v{version} not found in CADLIB_LIB_DIR, {search_var} or the \
         default library paths; linking will fail. Install it with {script}: \
         https://github.com/SimScaleGmbH/simscale-rust-cadlib/blob/v{version}/{script}"
    );
    println!("cargo:warning=for a non-default prefix, set CADLIB_LIB_DIR to its lib directory");
    if target_os == "linux" {
        println!("cargo:warning=or, on Linux, enable the `download` feature to skip installing it");
    }
}
