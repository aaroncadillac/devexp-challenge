# Git hooks run on commit: formatter + linter at minimum.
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
  };
}
