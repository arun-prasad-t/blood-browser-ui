# Working on Bloodkite

## Changes

1. Start a branch from `main` and open a pull request to `main`.
2. GitHub builds and tests what the change touches. [Desktop](.github/workflows/desktop.yml) covers Linux, macOS and Windows, and [Android](.github/workflows/android.yml) covers Android 9 to 16. The apps are in the run's artifacts, if you want to try them.
3. Merge when the checks are green, then delete the branch.

Before you push, `cargo test` runs the tests of everything written in Rust. `cargo run -p desktop -- --smoke` starts the desktop app and tries both modes.

The *arm (9)* job sometimes ends with "error setting PER_LINUX32 personality". Some of GitHub's machines can't run Android 9. Run the failed job again, and it usually gets another machine.

## Releases

1. In a pull request, raise `version` in [`Cargo.toml`](Cargo.toml). Every app takes its version from there. Run `cargo check` so that `Cargo.lock` follows.
2. In the same pull request, add a part for that version at the top of [`CHANGELOG.md`](CHANGELOG.md). It becomes the text of the release.
3. After merging, open [the Release workflow](https://github.com/arun-prasad-t/blood-browser-ui/actions/workflows/release.yml), choose **Run workflow** and keep `main`. Pushing a tag such as `v0.1.13` does the same.

The workflow builds and tests every app again. Only if everything passes does it publish the release with all files and their checksums.

The version may only go up, because Android refuses to install an older one over a newer one.

## Names that must stay

These date from earlier names of the browser. Changing them would lose people's tabs and bookmarks:

- the Android application id `com.bloodui.browser`
- the macOS bundle identifier `dev.lightbrowser.desktop`
- the data folder `light-browser` on computers

## Signing

`android/app/prototype.keystore` is a public key for test builds, so anyone could sign an app with it. Before Bloodkite goes to a store or to many people, it needs a private key, kept in the repository's secrets and never in its files. Android won't install an app signed with a new key over the old one, so everybody has to install it afresh once.
