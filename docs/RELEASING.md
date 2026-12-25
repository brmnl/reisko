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
2. **Author.** The workflow opens the pull request as GitHub's bot, and a
   squash merge would name the bot as author of the commit on `main`. Open
   the same change again from the maintainer's account, as one commit on a
   branch whose name starts with `release-plz-`, and close the pull request
   of the workflow. The tool takes a merged pull request as a release by
   this start of the branch name. Write the text of the new pull request by
   hand, because it becomes the commit message.
3. **Checks.** A push from an account starts CI. Pull requests opened by a
   workflow do not: close and reopen one to run the checks on it.
4. **Review.** Read the changelog section and compare it with
   `git log vA.B.C..main`, the commits since the last release. The tool
   lists the commits that change a file of a crate or the README. A commit
   that changes only workflows or files under `docs/` is not listed: add it
   by hand if users should know of it. Changes that alter solver results
   must be called out. Edit the section by pushing to the pull request
   branch.
5. **Merge.** The title of the pull request stays `chore: release vX.Y.Z`:
   the release job starts only for a commit with this start of its message.
   Set the repository variable `RELEASE_ENABLED` to `true`. The maintainer
   approves and squash merges the pull request.
6. **Tag and release.** After the merge, the `Release` workflow waits for an
   approval in the environment `release`. Then it creates the tag `vX.Y.Z`
   and a GitHub release with the changelog section as its text.
7. **Milestone.** Close the milestone of the release.

To preview a release without touching GitHub, run `release-plz update` in a
scratch clone. It writes the version and the changelog section to the working
tree.

Without a tag of an earlier release, the tool lists only the commits that
change the lead package or the README. This happened for 0.1.0, where the
section was completed by hand. It matters again only if the tags are lost.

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
- Set the repository variable `RELEASE_PR_ENABLED` to `true` to get the
  release pull request on every push. Without it the workflow is started by
  hand. `RELEASE_ENABLED` is set for a release, see the steps.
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
