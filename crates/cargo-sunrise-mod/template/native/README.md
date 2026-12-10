# {name}

Build, check and test this native mod with `cargo sunrise-mod build`, `cargo sunrise-mod check` and
`cargo sunrise-mod test`. The check and build commands run the mod's registration hooks through the
SDK's registration collector before their native compile; test runs Cargo tests against the pinned
SDK with `mod_api::testing` enabled.

## Releases

Follow [Releasing](https://github.com/sunrise-org/sunrise/blob/main/docs/modding/src/how-to/publish.md#releasing)
to register the repository and publish a version. `cargo sunrise-mod release patch` pushes the tag;
the generated `.github/workflows/sunrise-release.yml` calls Sunrise's shared workflow to build and
attest the source package. Commit `Cargo.lock` before releasing to keep the release's dependencies pinned.
