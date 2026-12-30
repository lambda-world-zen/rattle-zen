# Unofficial Rattle for Apple silicon

Download install.sh and run `bash install.sh` from a writable directory on an Apple silicon Mac with Python 3. It verifies the downloads, runs a folder permission example before and after an edit in two profiles and installs in a new rattle-mac-v1 directory. An optional first argument selects another new directory.

Run `./rattle-mac-v1/rattle-mac --app main.rt -o app` again after each change. Add `-O3` for optimized builds. The helper uses the native Mac target and reuses seven compiled library crates. It recompiles the application each time. The experimental incremental compiler still emits Linux executables. These builds use --unproved. The separate antt validator checks existing proofs.

The compiler and validator are the unchanged Apple silicon downloads in the parent directory. See its BUILD.md for source revisions and license notices. To reproduce the cache, unpack that compiler into a clean working directory and run package.sh from the source checkout. The archive includes both profiles, the helper and test sources, and the library notices.
