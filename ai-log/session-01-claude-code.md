# Sesión 01 — Claude Code (Sonnet 5.5, plan con Opus)

> Registro corrido de la conversación. El export crudo de la sesión se agrega junto a este archivo.

## Turno 1 — Petición del usuario (resumen fiel)

- Crear un grupo de WS escalables horizontalmente: un `POST /publish` en cualquier réplica llega a todos los clientes, sin importar a qué réplica estén conectados.
- Backplane propuesto por el usuario: **Redis pub/sub** (fácil de replicar en la nube).
- Mantener el contrato. Un UUID por petición publish = `id` del frame WS.
- `recipients` = el que contabiliza **la réplica que recibe el publish** (sockets locales).
- Replica id generado al arrancar y estable (`/healthz`, `welcome`).
- Rust. Pedir recomendación de balanceador (interno en Rust o herramienta estándar).
- Asumir sólo Nix + Docker; el resto vía devenv. Redis como servicio extra en Compose junto a ws-app.
- Config en templates PKL que rendericen TOML; secretos sólo como env vars.
- Mantener registro de la conversación en `ai-log/`.

## Entorno observado (antes de implementar)

- Instalado: docker 29.8.1, cargo, node 24, redis-server (brew).
- Corrección (turno 2): el usuario confirmó que nix, devenv y pkl sí están instalados. Faltaban en el PATH del shell: nix 2.35.4 (`/nix/var/nix/profiles/default/bin`), devenv 2.4.0 (`~/.nix-profile/bin`), pkl 0.33.2 (`/opt/homebrew/bin`). Se validará con las herramientas reales.

## Decisiones / notas

- Per `~/.claude/CLAUDE.md`: planeación con subagente Opus, implementación con Sonnet.
- Subagente Plan (Opus) lanzado para diseñar estructura, crates, PKL, LB y orden de commits.

## Turno 2

- Usuario: "ya tengo nix, devenv y pkl instalados". Se verificó y se agregaron rutas al PATH en los comandos.

## Turno 3 — Plan de Opus recibido y primer paso

- El subagente Opus entregó el plan (Rust+axum+tokio, Redis pub/sub con `broadcast` local, HAProxy con `server-template` DNS, PKL → compose/haproxy/app.toml/stack.env commiteados, drain escalonado, política de slow consumer = cerrar 1008, `/readyz` aditivo, 503 `backplane_unavailable` nuevo).
- Usuario (mid-turn): todo lo ajeno a Docker + Nix + devenv debe venir de `devenv shell` (pkl, rust, cargo, node), y los `.nix` deben estar estructurados. → `devenv.nix` ahora sólo hace `imports` de `nix/languages.nix`, `nix/hooks.nix`, `nix/scripts.nix`. Desde aquí uso únicamente `devenv shell -- ...` para cargo/pkl/node.
- Error propio corregido: faltaba el input `git-hooks` en `devenv.yaml` (devenv lo exige explícitamente).
- Versiones obtenidas de Nix: rustc 1.100.1, pkl 0.32.2 (la de brew 0.33.2 NO se usa), node 22.24.
- Nota: el plan asumía rust 1.81 local/1.9x; en Nix hay 1.100.1, el Dockerfile debe usar una imagen rust equivalente.

## Turno 4 — Servicio Rust (commit `feat(service)`)

- Implementado: config TOML + `PUBLISH_TOKEN` env obligatorio, auth en tiempo constante (sha256+ct_eq), `/publish` con el mismo orden de errores que el legacy (401→413→invalid_json→missing_data), `/healthz`, `/readyz` (aditivo), `/ws` con `tokio::broadcast` como fan-out local, Redis pub/sub con reconexión+resubscribe, slow consumer = cierre, drain SIGTERM con cierres 1001 con jitter, subcomando `healthcheck`.
- Las versiones de crates resultaron más nuevas de lo que el plan asumía (redis 1.x, rand 0.10, sha2 0.11, reqwest 0.13); compiló a la primera.
- Tests (con `redis-server` real desde devenv): contrato HTTP, cross-replica, matar réplica, reinicio de Redis (resubscribe), slow consumer, drain.
- Dos fallos propios: (1) `sed -i` de GNU en macOS (BSD) → usé perl; (2) el test de slow consumer fallaba porque yo dropeaba al cliente "rápido" al terminar su tarea (contador llegaba a 0, no a 1) y además 25 MB cabían en buffers de loopback → subí a ~126 MB y mantengo el socket vivo. El servicio estaba bien; el test no.

## Turno 5 — PKL, Docker, devenv scripts, docs

- PKL: schema con constraints; templates compose/haproxy/app.toml/env; `render.pkl` también emite `stack.json` para forzar toda la validación. Error propio: mi prueba de rechazo con `-x project` era inválida (no fuerza propiedades; `hidden _check` es lazy) → todo se aceptaba. Corregido con constraints de tipo; 8 configs inválidas ahora se rechazan.
- Dockerfile: el binario salía con 0 sin logs (stub de caché); `touch` de fuentes. Imagen distroless.
- Puerto 8080 ocupado por el cluster `kind` del usuario → NO se detuvo; puerto público 8088 en PKL.
- Docker Desktop estaba apagado → se abrió con `open -a Docker`.
- Un comando con `rm` fue bloqueado por el check de seguridad; se rehízo sin borrar.
- Verificado: `stack:check` PASS con 3 réplicas (1200/1200, p99 14ms); `stack:chaos` PASS con 1 réplica muerta (p95 ~1s por reintento de HAProxy); reinicio de Redis OK; `docker stop` → drain, exit 0 en ~3s.
- Pendiente (honesto): memoria por conexión no medida, sin métricas OTel, "experiencia previa en Rust" en ARCHITECTURE §11 la debe llenar el autor.
