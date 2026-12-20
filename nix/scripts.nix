# The four scripts required by the challenge (+ stack:chaos). They only assume
# Docker on the host; pkl, node, etc. come from this devenv.
{ pkgs, ... }:

let
  compose = "docker compose -f service/generated/compose.yml";

  # Secrets never live in PKL or git: use $PUBLISH_TOKEN, else a random token
  # persisted in the git-ignored .secrets/ directory.
  ensureToken = ''
    if [ -z "''${PUBLISH_TOKEN:-}" ]; then
      mkdir -p "$DEVENV_ROOT/.secrets"
      if [ ! -s "$DEVENV_ROOT/.secrets/publish_token" ]; then
        head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n' > "$DEVENV_ROOT/.secrets/publish_token"
      fi
      PUBLISH_TOKEN="$(cat "$DEVENV_ROOT/.secrets/publish_token")"
    fi
    export PUBLISH_TOKEN
  '';
in
{
  # pkl runs on the JVM; silence the native-access warning.
  env.JDK_JAVA_OPTIONS = "--enable-native-access=ALL-UNNAMED";

  scripts."config:render" = {
    description = "Evaluate the PKL modules and write every generated config file";
    exec = ''
      set -euo pipefail
      cd "$DEVENV_ROOT"
      pkl eval -m service/generated service/config/render.pkl
    '';
  };

  scripts."stack:up" = {
    description = "Render config, build images and start the stack";
    exec = ''
      set -euo pipefail
      cd "$DEVENV_ROOT"
      config:render >/dev/null
      ${ensureToken}
      ${compose} up --build -d --wait
      set -a; . service/generated/stack.env; set +a
      echo "stack up: $APP_REPLICAS replicas behind $WS_URL"
    '';
  };

  scripts."stack:check" = {
    description = "Run broadcast-check against the running stack (>= 2 replicas)";
    exec = ''
      set -euo pipefail
      cd "$DEVENV_ROOT"
      set -a; . service/generated/stack.env; set +a
      ${ensureToken}
      node tools/broadcast-check.mjs \
        --ws "$WS_URL" --publish "$PUBLISH_URL" \
        --token "$PUBLISH_TOKEN" \
        --clients "''${CLIENTS:-60}" --messages "''${MESSAGES:-20}" \
        --min-nodes "''${MIN_NODES:-2}"
    '';
  };

  scripts."stack:down" = {
    description = "Stop the stack";
    exec = ''
      set -euo pipefail
      cd "$DEVENV_ROOT"
      ${ensureToken}
      ${compose} down --remove-orphans
    '';
  };

  scripts."stack:chaos" = {
    description = "Kill one ws-app replica, then prove broadcasts still reach the others";
    exec = ''
      set -euo pipefail
      cd "$DEVENV_ROOT"
      ${ensureToken}
      victim="$(${compose} ps -q ws-app | head -n1)"
      echo "killing replica container $victim"
      docker kill "$victim" >/dev/null
      MIN_NODES="''${MIN_NODES:-2}" stack:check
    '';
  };
}
