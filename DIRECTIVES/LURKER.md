# Lurker as the first AirStrike target

Use AirStrike’s normal workflow to set up Feature Testing for Lurker. Paths are relative to the AirStrike repository root.

1. Use `../lurker` as the product source repository for white-box testing.
2. Read all 11 build hosts from `../lurker/tools/lurker-build/conf/site.toml`.
3. Retrieve the latest published build from the configured package directory. Use its `manifest.json` to match each host to its package.
4. Have AirStrike’s local Codex agents assess the source and build, define the testing strategy, create the Spec Matrices and write executable test cases in `../lurker-test-suites`.

AirStrike stores the assessment, strategy, matrices, case metadata and run records in its PostgreSQL database.
