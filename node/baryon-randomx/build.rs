//! Builds the vendored RandomX library and Baryon's shim around it. Added
//! by the Baryon project, 2026.
//!
//! - The source is always the tree in `vendor/RandomX`, and it is checked
//!   against `vendor/RandomX.sha256` before anything is compiled. The script
//!   reads no environment variable and looks for no system library that
//!   could take its place.
//! - RandomX is always built as CMake's `Release` configuration, which is
//!   upstream's default, whatever the cargo profile. (For an MSVC target
//!   with no generator named, the `cmake` crate replaces the options of that
//!   configuration, the level of optimisation among them; this script does
//!   nothing about that.)
//! - Only the static library is built: not upstream's test, code-generator
//!   and benchmark programs. It is configured from nothing every time this
//!   script runs, so that CMake's cache keeps nothing of an earlier
//!   environment.
//! - Upstream's portable build (`ARCH=default`), not one tuned to the
//!   machine that builds it: the binary must run on other machines, and
//!   RandomX picks its AES and Argon2 code paths when it runs. To keep it
//!   so, RandomX and the shim are compiled without the options that the
//!   environment would add: `CFLAGS`, `CXXFLAGS` and `CPPFLAGS` under each
//!   of their names, options written beside the compiler's name in `CC` or
//!   `CXX`, Clang's `CCC_OVERRIDE_OPTIONS`, and the processor that rustc is
//!   told to build for. `CRATE_CC_NO_DEFAULTS`, which would take away the
//!   `cc` crate's own options for the target, is left out as well. Where
//!   upstream's `CMakeLists.txt` checks the compiler for the options that
//!   its portable build is made of (x86-64 with 64-bit pointers, not MSVC),
//!   the script then stops the build unless those checks passed.
//!
//! What the script does not check: a compiler that is itself a wrapper
//! script; a compiler cache that the `cc` crate puts ahead of the compiler
//! (it compiles the shim through one, never RandomX); a CMake toolchain file
//! (the script warns about one); a compiler launcher given to CMake
//! (`CMAKE_C_COMPILER_LAUNCHER` and its like); a sanitizer that rustc is
//! told to use, which the `cc` crate passes on; the other variables that a
//! compiler or `make` reads by itself (include paths such as `CPATH`,
//! Clang's configuration files, `CL` for cl.exe, `GNUMAKEFLAGS`,
//! `MAKEFILES`); which programs `PATH` leads to, or `CMAKE_PREFIX_PATH` and
//! `CMAKE_PROGRAM_PATH`, by which CMake looks for `make`; a `cmake` program
//! named by the environment; a cargo configuration that replaces this crate.
//! The test of what was actually built is the self-check of this crate
//! (`Engine::start`, which a node on a RandomX network runs before it loads
//! its state) and the crate's own tests.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use sha2::Digest;
use sha2::Sha256;

/// The variables through which the environment adds options to a C or C++
/// compiler, as the `cc` crate and CMake read them.
const OPTION_VARIABLES: [&str; 3] = ["CFLAGS", "CXXFLAGS", "CPPFLAGS"];

/// Variables that change the options too, each read under this one name.
/// Clang rewrites its own command line by the first. By the second, the `cc`
/// crate leaves out its own options for the target.
const ONE_NAME_OPTION_VARIABLES: [&str; 2] = ["CCC_OVERRIDE_OPTIONS", "CRATE_CC_NO_DEFAULTS"];

/// Among what the `cmake` crate takes from the environment, what this script
/// does not check: a toolchain file, the generator, the `cmake` program
/// itself, and where CMake looks for programs first. A change of any of them
/// runs the script again.
const CMAKE_VARIABLES: [&str; 4] = [
    "CMAKE_TOOLCHAIN_FILE",
    "CMAKE_GENERATOR",
    "CMAKE",
    "CMAKE_PREFIX_PATH",
];

/// Among what CMake itself takes from the environment, what this script does
/// not check: a launcher to run each compiler through, options for the
/// linker, which only the checks of the configuration use (the library is a
/// static one), and one more place to look for programs. A change of any of
/// them runs the script again.
const VARIABLES_OF_CMAKE_ITSELF: [&str; 4] = [
    "CMAKE_C_COMPILER_LAUNCHER",
    "CMAKE_CXX_COMPILER_LAUNCHER",
    "LDFLAGS",
    "CMAKE_PROGRAM_PATH",
];

/// Compiler options that change floating-point results, or that tune the
/// code to the machine that builds it. RandomX is a consensus function over
/// IEEE-754 doubles, so a build with any of these is refused.
///
/// A second check, not the first: the options of the environment have been
/// left out by then, so this looks at what the `cc` crate adds by itself.
/// With the version of that crate in use, on x86-64 Linux, it adds none of
/// them; the check is there for a later version or another target.
const REFUSED_OPTIONS: [&str; 15] = [
    "-ffast-math",
    "-Ofast",
    "-funsafe-math-optimizations",
    "-fassociative-math",
    "-freciprocal-math",
    "-ffinite-math-only",
    "-fno-signed-zeros",
    "-fapprox-func",
    "-ffp-contract=fast",
    "-ffp-model=fast",
    "-mrecip",
    "/fp:fast",
    "-march=native",
    "-mcpu=native",
    "-mtune=native",
];

/// The checks of the compiler in upstream's `CMakeLists.txt` that must pass
/// for its portable build for x86-64, each with the option that it lets in:
/// hardware AES for C++ and for C, and the SSSE3 and AVX2 code of Argon2.
const CHECKS_OF_THE_PORTABLE_BUILD: [(&str, &str); 4] = [
    ("_maes_cxx", "-maes"),
    ("_maes_c", "-maes"),
    ("HAVE_SSSE3", "-mssse3"),
    ("HAVE_AVX2", "-mavx2"),
];

fn main() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let vendor = manifest_dir.join("vendor");
    let source = vendor.join("RandomX");
    let shim = manifest_dir.join("shim");

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", shim.display());
    println!("cargo:rerun-if-changed={}", vendor.display());

    check_vendored_tree(&vendor);
    leave_out_options_of_the_environment();
    let c = Compiler::find(false);
    let cxx = Compiler::find(true);
    c.refuse_options_that_change_results();
    cxx.refuse_options_that_change_results();

    // CMake keeps in its build directory what it once took from the
    // environment (a toolchain file, a compiler launcher, the outcome of
    // its checks of the compiler), so it starts from an empty one.
    let randomx_build = out_dir.join("build");
    match fs::remove_dir_all(&randomx_build) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => panic!("cannot remove {}: {error}", randomx_build.display()),
    }

    // RandomX: the static library only, upstream's portable build. CMake
    // reads `CC` and `CXX` by itself when the `cmake` crate does not name
    // the compilers to it (with a toolchain file, and on some Windows
    // hosts): it finds the compilers alone there, as the shim gets them.
    cmake::Config::new(&source)
        .out_dir(&out_dir)
        .init_c_cfg(c.build())
        .init_cxx_cfg(cxx.build())
        .env("CC", &c.program)
        .env("CXX", &cxx.program)
        .profile("Release")
        .define("ARCH", "default")
        .define("BUILD_SHARED_LIBS", "OFF")
        .build_target("randomx")
        .build();
    check_portable_build(&randomx_build);

    // The shim. Its archive goes ahead of RandomX's on the link line,
    // because it is the one that needs the other.
    cxx.build()
        .std("c++14")
        .include(source.join("src"))
        .include(&shim)
        .file(shim.join("baryon_randomx_shim.cpp"))
        .warnings(true)
        .extra_warnings(true)
        .compile("baryon_randomx_shim");

    // Single-configuration generators put the archive in the build
    // directory, multi-configuration ones in a directory named after the
    // configuration.
    println!("cargo:rustc-link-search=native={}", randomx_build.display());
    println!(
        "cargo:rustc-link-search=native={}",
        randomx_build.join("Release").display()
    );
    println!("cargo:rustc-link-lib=static=randomx");
}

/// Stops the build unless `vendor/RandomX` holds exactly the files that
/// `vendor/RandomX.sha256` lists, with those contents.
fn check_vendored_tree(vendor: &Path) {
    let manifest_path = vendor.join("RandomX.sha256");
    let manifest = fs::read_to_string(&manifest_path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", manifest_path.display()));

    let mut expected = BTreeMap::new();
    for line in manifest.lines() {
        let (digest, path) = line
            .split_once("  ")
            .unwrap_or_else(|| panic!("malformed line in RandomX.sha256: {line}"));
        assert!(
            expected
                .insert(path.to_owned(), digest.to_owned())
                .is_none(),
            "{path} is listed twice in RandomX.sha256"
        );
    }
    assert!(!expected.is_empty(), "RandomX.sha256 lists no files");

    let mut actual = BTreeMap::new();
    collect_digests(vendor, &vendor.join("RandomX"), &mut actual);

    let mut differences = Vec::new();
    for (path, digest) in &expected {
        match actual.get(path) {
            None => differences.push(format!("missing: {path}")),
            Some(found) if found != digest => differences.push(format!("changed: {path}")),
            Some(_) => {}
        }
    }
    for path in actual.keys() {
        if !expected.contains_key(path) {
            differences.push(format!("not in the manifest: {path}"));
        }
    }
    assert!(
        differences.is_empty(),
        "the vendored RandomX tree differs from vendor/RandomX.sha256:\n  {}\n\
         The tree must be upstream's, byte for byte; see the README of this crate.",
        differences.join("\n  ")
    );
}

/// The SHA-256 digest of every file under `directory`, keyed by its path
/// relative to `root`, with `/` between the parts.
fn collect_digests(root: &Path, directory: &Path, digests: &mut BTreeMap<String, String>) {
    let entries = fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("cannot list {}: {error}", directory.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        let file_type = fs::symlink_metadata(&path)
            .unwrap_or_else(|error| panic!("cannot stat {}: {error}", path.display()))
            .file_type();
        if file_type.is_dir() {
            collect_digests(root, &path, digests);
            continue;
        }
        assert!(
            file_type.is_file(),
            "{} is neither a file nor a directory",
            path.display()
        );

        let contents = fs::read(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let digest: String = Sha256::digest(&contents)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let relative = path
            .strip_prefix(root)
            .expect("the path is under the root")
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        digests.insert(relative, digest);
    }
}

/// The options that the compiler command of this tool holds beside the
/// compiler and the `cc` crate's own arguments: the ones written after the
/// compiler's name in `CC` or `CXX`. A compiler cache ahead of the compiler
/// (the `cc` crate takes one from `CC`, `CXX` or `RUSTC_WRAPPER`) is not an
/// option and is not among them.
fn options_beside_the_compiler(tool: &cc::Tool) -> Vec<OsString> {
    // The whole command is the compiler cache, if there is one, then the
    // compiler, then these options, then the arguments of the `cc` crate.
    let command = tool.to_command();
    let ahead_of_the_arguments = command.get_args().count().saturating_sub(tool.args().len());
    let mut beside = command.get_args().take(ahead_of_the_arguments);
    if command.get_program() != tool.path().as_os_str() {
        // The program is the cache, and the compiler is its first argument.
        beside.next();
    }

    beside.map(OsStr::to_owned).collect()
}

/// The C or the C++ compiler of this build.
struct Compiler {
    cpp: bool,

    /// The compiler itself, without a compiler cache ahead of it and without
    /// options beside it.
    program: PathBuf,

    /// Whether the `cc` crate is told to run `program` and nothing else,
    /// because the environment writes options beside the compiler.
    alone: bool,
}

impl Compiler {
    /// Looks at the compiler that the `cc` crate finds through the
    /// environment (`CC`, `CXX` and their variants) or by its own defaults.
    ///
    /// Usually no options are written beside it, and the `cc` crate's own
    /// choice is used as it is. If there are, the compiler is used alone,
    /// and the script says what it leaves out: the shim would get such
    /// options, and the check of the arguments could not see them. RandomX
    /// gets them in neither case. The `cmake` crate passes on the path of
    /// the compiler and the `cc` crate's own arguments, and CMake is given a
    /// `CC` and a `CXX` that hold the path alone.
    fn find(cpp: bool) -> Self {
        // With cargo metadata on, so that a change of compiler in the
        // environment runs this script again.
        let mut probe = cc::Build::new();
        probe.cpp(cpp).inherit_rustflags(false).warnings(false);
        let found = probe.get_compiler();

        let options = options_beside_the_compiler(&found);
        if !options.is_empty() {
            let options: Vec<_> = options
                .iter()
                .map(|option| option.to_string_lossy())
                .collect();
            println!(
                "cargo:warning=baryon-randomx: `{}`, written beside {} in the environment, \
                 is not applied to RandomX and its shim",
                options.join(" "),
                found.path().display()
            );
        }

        Self {
            cpp,
            program: found.path().to_owned(),
            alone: !options.is_empty(),
        }
    }

    /// How everything here is compiled: by the compiler that the `cc` crate
    /// finds, or by the program alone (see [`Compiler::find`]), with the
    /// options of the `cc` crate for the target and without the processor
    /// and the features that it would take from rustc's flags. So
    /// `-C target-cpu=native` tunes the Rust code only. A sanitizer that
    /// rustc is told to use is still passed on by the `cc` crate.
    fn build(&self) -> cc::Build {
        let mut build = cc::Build::new();
        build.cpp(self.cpp).inherit_rustflags(false);
        if self.alone {
            build.compiler(&self.program);
        }

        build
    }

    /// Stops the build if the command of this compiler holds an option
    /// beside the `cc` crate's own arguments, or if those arguments hold an
    /// option from [`REFUSED_OPTIONS`]. They are what the shim is compiled
    /// with and what the `cmake` crate passes on to RandomX, where
    /// upstream's `CMakeLists.txt` adds its own.
    fn refuse_options_that_change_results(&self) {
        let tool = self.build().warnings(false).get_compiler();
        assert!(
            tool.path() == self.program,
            "the compiler is {}, and it was {} a moment ago",
            tool.path().display(),
            self.program.display()
        );

        // No option is on the command line but these arguments:
        // `Compiler::find` has seen to that.
        let beside = options_beside_the_compiler(&tool);
        assert!(
            beside.is_empty(),
            "the command of {} holds options that this script did not expect: {beside:?}",
            tool.path().display()
        );
        if let Some(option) = refused_option(tool.args()) {
            panic!(
                "refusing to build RandomX with {}: it changes floating-point results \
                 or ties the code to this machine",
                option.to_string_lossy()
            );
        }
    }
}

/// Each name under which the `cc` crate reads this variable: for the target
/// with dashes and with underscores, for the host or the target as a whole,
/// and plain.
fn names_of(variable: &str) -> [String; 5] {
    let target = env::var("TARGET").expect("cargo sets TARGET");
    let target_with_underscores = target.replace(['-', '.'], "_");

    [
        format!("{variable}_{target}"),
        format!("{variable}_{target_with_underscores}"),
        format!("HOST_{variable}"),
        format!("TARGET_{variable}"),
        variable.to_owned(),
    ]
}

/// The names under which the `cmake` crate looks for this variable, in its
/// order: the first one that is set is the one it uses (`getenv_target_os`
/// in version 0.1 of that crate).
fn names_for_cmake(variable: &str, host: &str, target: &str) -> [String; 4] {
    let kind = if host == target { "HOST" } else { "TARGET" };

    [
        format!("{variable}_{target}"),
        format!("{variable}_{}", target.replace('-', "_")),
        format!("{kind}_{variable}"),
        variable.to_owned(),
    ]
}

/// Takes the compiler options of the environment out of this build, so that
/// they reach neither RandomX nor the shim, and says so when there were
/// any. Must run before anything here uses the `cc` or `cmake` crates, which
/// copy the environment. Warns about a CMake toolchain file, which can name
/// any compiler and any option and which this script does not read.
fn leave_out_options_of_the_environment() {
    let by_every_name = OPTION_VARIABLES
        .iter()
        .flat_map(|variable| names_of(variable));
    let by_one_name = ONE_NAME_OPTION_VARIABLES
        .iter()
        .map(|name| (*name).to_owned());
    for name in by_every_name.chain(by_one_name) {
        if env::var_os(&name).is_some() {
            println!("cargo:warning=baryon-randomx: {name} is not applied to RandomX and its shim");
            env::remove_var(&name);
        }
    }

    let host = env::var("HOST").expect("cargo sets HOST");
    let target = env::var("TARGET").expect("cargo sets TARGET");
    for variable in CMAKE_VARIABLES {
        for name in names_for_cmake(variable, &host, &target) {
            println!("cargo:rerun-if-env-changed={name}");
        }
    }
    for name in VARIABLES_OF_CMAKE_ITSELF {
        println!("cargo:rerun-if-env-changed={name}");
    }

    // The `cmake` crate takes the first of these names that is set. An empty
    // value names no file, and CMake then configures without one.
    let toolchain_file = names_for_cmake("CMAKE_TOOLCHAIN_FILE", &host, &target)
        .into_iter()
        .find_map(|name| env::var_os(&name).map(|file| (name, file)))
        .filter(|(_, file)| !file.is_empty());
    if let Some((name, file)) = toolchain_file {
        // CMake looks for a relative name in its build directory first,
        // where cargo would not: only a full path can be watched.
        if Path::new(&file).is_absolute() {
            println!("cargo:rerun-if-changed={}", Path::new(&file).display());
        }
        println!(
            "cargo:warning=baryon-randomx: RandomX is configured with the CMake toolchain \
             file of {name}, whose compiler and options this build does not check"
        );
    }
}

/// The first of these arguments that is an option from [`REFUSED_OPTIONS`].
fn refused_option(arguments: &[OsString]) -> Option<&OsString> {
    arguments.iter().find(|argument| {
        REFUSED_OPTIONS
            .iter()
            .any(|option| argument.as_os_str() == OsStr::new(option))
    })
}

/// Stops the build if upstream's configuration for x86-64 left out one of
/// the compiler options that its portable build is made of. It adds each
/// only when a check of the compiler passes, and a library without one
/// computes the same hashes, more slowly (software AES, or Argon2 without
/// its SSSE3 or AVX2 code). Nothing else in the build says so; one test of
/// this crate does, on a processor that has the feature.
fn check_portable_build(build_directory: &Path) {
    // Where upstream's `CMakeLists.txt` makes those checks.
    let of_the_target = |name: &str| env::var(name).unwrap_or_default();
    if of_the_target("CARGO_CFG_TARGET_ARCH") != "x86_64"
        || of_the_target("CARGO_CFG_TARGET_POINTER_WIDTH") != "64"
        || of_the_target("CARGO_CFG_TARGET_ENV") == "msvc"
    {
        return;
    }

    // Values of the environment end up in this file (a path, options for
    // the linker), and they need not be text. The entries looked for are.
    let cache_path = build_directory.join("CMakeCache.txt");
    let cache = fs::read(&cache_path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", cache_path.display()));
    let cache = String::from_utf8_lossy(&cache);
    for (check, option) in CHECKS_OF_THE_PORTABLE_BUILD {
        assert!(
            cmake_check_passed(&cache, check),
            "RandomX was configured without {option}: the check {check} is not recorded \
             as passed in {}",
            cache_path.display()
        );
    }
}

/// Whether this text of a CMake cache records the check as passed: an entry
/// of that name, of whatever type, with the value 1.
fn cmake_check_passed(cache: &str, check: &str) -> bool {
    cache.lines().any(|line| {
        line.split_once('=').is_some_and(|(entry, value)| {
            value == "1" && entry.split_once(':').is_some_and(|(name, _)| name == check)
        })
    })
}
