# Git hooks run on commit: formatter + linter (+ generated-config drift check).
{
  git-hooks.hooks = {
    rustfmt = {
      enable = true;
      entry = "cargo fmt --manifest-path service/Cargo.toml --check";
      files = "^service/.*\\.rs$";
      pass_filenames = false;
    };
    clippy = {
      enable = true;
      entry = "cargo clippy --manifest-path service/Cargo.toml --all-targets -- -D warnings";
      files = "^service/.*\\.rs$";
      pass_filenames = false;
    };
    # Generated files are committed; fail if PKL changed without re-rendering.
    config-drift = {
      enable = true;
      entry = "bash -c 'config:render && git diff --exit-code -- service/generated'";
      files = "^service/config/";
      pass_filenames = false;
    };
  };
}
