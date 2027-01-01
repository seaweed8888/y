# Y delivery

- A fix to the Codex wrapper is delivered through the normal Windows package and verified with plain `y codex` from PATH. Build the package from the changed source, verify the version that resolves, and exercise the fixed behavior through the installed launcher.
- Apply local fixes to the user's existing install channel and stable install path when working on their machine. Keep checkout and test executables in verification commands. User-facing launch instructions use `y codex`.
- Give downloadable updates a new version. State which installed build and package you verified, and whether the release has been published. A checkout build alone does not update an installed or downloadable copy.
