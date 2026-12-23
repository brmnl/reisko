# Releasing

The workspace is released as one unit. All crates share the version in
`[workspace.package]`. One tag `vX.Y.Z` and one GitHub release mark each
version. [release-plz](https://release-plz.dev) prepares the release from the
commit history, which is why commits follow Conventional Commits.

## Versions

Versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
While the major version is 0:

- a breaking change or a new feature raises the minor version;
- a fix raises the patch version.

The minimum supported Rust version is raised only in a minor release.

## Steps

1. **Release pull request.** The `Release` workflow opens or updates a pull
   request named `chore: release vX.Y.Z`. It contains the new version in
   `Cargo.toml` and `Cargo.lock`, the new section of `CHANGELOG.md` and the
   result of the semver check. The workflow runs on every push to `main` when
   the repository variable `RELEASE_PR_ENABLED` is `true`, and it can be
   started by hand under Actions at any time.
2. **Checks.** Pull requests opened by a workflow do not start CI. Close and
   reopen the release pull request once to run the checks.
3. **Review.** Read the changelog section. Changes that alter solver results
   must be called out. Edit the section by pushing to the pull request branch.
4. **Merge.** The maintainer approves and squash merges the pull request.
5. **Tag and release.** After the merge, the `Release` workflow creates the
   tag `vX.Y.Z` and a GitHub release with the changelog section as its text.
   This needs the repository variable `RELEASE_ENABLED` set to `true`.
6. **Milestone.** Close the milestone of the release.

To preview a release without touching GitHub, run `release-plz update` in a
scratch clone. It writes the version and the changelog section to the working
tree.

## Crates

`release-plz.toml` names one lead package. It carries the changelog, the tag
and the GitHub release of the whole workspace.

- Every other crate must be listed in `changelog_include` of the lead
  package. CI fails if a crate is missing.
- A crate that was added after the last release has no tag yet, and
  release-plz stops with "cannot find package". Add this entry for the first
  release that contains the crate, and remove it afterwards:

  ```toml
  [[package]]
  name = "reisko-example"
  git_only = false
  ```

## One-time setup

These settings are made by the maintainer.

- Allow GitHub Actions to create pull requests, under Settings, Actions,
  General, Workflow permissions.
- Set the repository variables `RELEASE_PR_ENABLED` and `RELEASE_ENABLED` to
  `true`.
- Create the `release` environment and protect it with required reviewers.

## Publishing to crates.io

Publishing is disabled. To enable it:

1. Publish each crate once by hand, in dependency order.
2. Configure trusted publishing for each crate on crates.io, with this
   repository, the workflow `release-plz.yml` and the environment `release`.
3. Set `publish = true` in `release-plz.toml` and the repository variable
   `CRATES_IO_PUBLISH` to `true`.

No registry token is stored. The workflow exchanges a short-lived identity
token for a publishing token at release time.
