# Toolchains and CLIs. Nothing here may be assumed to exist on the host.
{ pkgs, ... }:

{
  languages.rust = {
    enable = true;
    channel = "stable";
    components = [ "rustc" "cargo" "clippy" "rustfmt" "rust-analyzer" ];
  };

  languages.javascript = {
    enable = true;
    package = pkgs.nodejs_22;
  };

  packages = [
    pkgs.pkl
    pkgs.git
    pkgs.redis # redis-cli / redis-server for integration tests
  ];
}
