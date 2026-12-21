# Entry point. Everything except Nix, devenv and Docker comes from here.
# Split by concern under ./nix so each file stays small.
{
  imports = [
    ./nix/languages.nix
    ./nix/hooks.nix
    ./nix/scripts.nix
  ];
}
