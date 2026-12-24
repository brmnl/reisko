//! Runs the examples of the crate, so that they keep working.
//!
//! Each example is a module of this test, and its test calls the `main`
//! function that the example program runs. The function is `pub(crate)` so
//! that the test can call it.

#[path = "../examples/pack.rs"]
mod pack;
#[path = "../examples/preflop.rs"]
mod preflop;
#[path = "../examples/push_fold.rs"]
mod push_fold;
#[path = "../examples/river.rs"]
mod river;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn the_push_fold_example_runs() -> TestResult {
    push_fold::main()
}

#[test]
fn the_river_example_runs() -> TestResult {
    river::main()
}

#[test]
fn the_preflop_example_runs() -> TestResult {
    preflop::main()
}

#[test]
fn the_pack_example_runs() -> TestResult {
    // The example compares what it reads from its pack with the solver
    // that wrote the pack, and fails if they differ.
    #[cfg(unix)]
    let planted = links::plant()?;
    let ran = pack::main();
    #[cfg(unix)]
    planted.check()?;
    ran
}

/// Links that wait in the temporary directory of the system at names with
/// the number of this process, where the pack example writes.
#[cfg(unix)]
mod links {
    use std::fs;
    use std::path::PathBuf;

    /// The links and what they point to.
    pub(crate) struct Planted {
        links: [PathBuf; 2],
        file: PathBuf,
        directory: PathBuf,
    }

    /// Plants a link to a file at the name of the pack that an earlier
    /// version of the example wrote, and a link to a directory at the first
    /// name of the directory of the example.
    pub(crate) fn plant() -> Result<Planted, Box<dyn std::error::Error>> {
        let number = std::process::id();
        let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("reisko-example-links");
        if directory.exists() {
            fs::remove_dir_all(&directory)?;
        }
        fs::create_dir_all(directory.join("directory"))?;
        let file = directory.join("file.txt");
        fs::write(&file, "kept")?;
        let temporary = std::env::temp_dir();
        let links = [
            temporary.join(format!("reisko-example-{number}.pack")),
            temporary.join(format!("reisko-example-{number}-0")),
        ];
        for (link, target) in links.iter().zip([&file, &directory.join("directory")]) {
            // A link that an earlier process of this number left behind.
            if fs::symlink_metadata(link).is_ok_and(|found| found.is_symlink()) {
                fs::remove_file(link)?;
            }
            std::os::unix::fs::symlink(target, link)?;
        }
        Ok(Planted {
            links,
            file,
            directory,
        })
    }

    impl Planted {
        /// Checks that nothing was written through the links and that the
        /// example removed its directory, and removes the links.
        pub(crate) fn check(self) -> Result<(), Box<dyn std::error::Error>> {
            let number = std::process::id();
            let next = std::env::temp_dir().join(format!("reisko-example-{number}-1"));
            let found = [
                fs::read_to_string(&self.file)? == "kept",
                fs::read_dir(self.directory.join("directory"))?.count() == 0,
                self.links
                    .iter()
                    .all(|link| fs::symlink_metadata(link).is_ok_and(|found| found.is_symlink())),
                !next.exists(),
            ];
            for link in &self.links {
                // The earlier version removed its link itself.
                let _ = fs::remove_file(link);
            }
            fs::remove_dir_all(&self.directory)?;
            assert_eq!(found, [true; 4]);
            Ok(())
        }
    }
}
