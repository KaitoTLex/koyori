# Linux packaging

Use `nix build .` or `nix run . -- --version`. For an untracked snapshot replace `.` with `path:$PWD`. `nix run .#fullscreen` opens kitty. Neither package bundles a harness CLI: koyori looks for claude, codex, agy and dsh in `~/.local/bin` and on PATH, and with none found runs the offline Fake harness. Git, curl and CA paths are compiled in, not looked up on PATH. The default package includes the matching runtime at `share/koyori/koyori.nvim`; `packages.${system}.koyori-nvim` is the same runtime root. Add it directly to runtimepath. `overlays.default` exports `koyori` and `koyori-nvim` from the pinned input, not the consumer's toolchain.

Import `inputs.koyori.homeManagerModules.default` and for example set:

```nix
programs.koyori = {
  enable = true;
  settings.remote_interrupt = false;
  keybindings."<leader>ff" = "compose";
  harnesses.claude.path = "/run/current-system/sw/bin/claude";
  gateways.demo = { kind = "openrouter"; keyFile = "/run/agenix/koyori"; };
};
```

Config only: no services, activation scripts, packages or editor changes. `package` exposes the selected client to consumers; install separately if desired. `settings` accepts mono, vim, harness (auto, claude, agy, codex, dsh or fake), remote_interrupt, remote_todo, claude.model and docs. `theme` is the full base16 map; it and `keybindings` get separate conf.d files. Use either an absolute path or a package with a main program for the Claude adapter. No other external adapter is implemented. Use only public metadata in settings and routes. Never include secret text, a Nix path literal, interpolated secret or a secret file in the source. `keyFile` must be a runtime absolute string outside the store; it is never read by the module. Follow gateway file ownership and permissions rules. Do not edit symlinked files: use a separate override.toml. `harness-doctor` is passive; `doctor` without configured routes falls back to it, otherwise doctor can make gateway GETs.

## Tests

`nix flake check` runs the locked workspace tests as part of the package, fmt, clippy, module evaluation with a minimal XDG option and read-only TOML smoke test, fake PTYs, loopback gateway, native Neovim float and upstream ToggleTerm. `nix run .#test-vix1 -- /absolute/path/to/vix1/bin/nvim` (or set VIX1_NVIM) selects an optional editor executable, not a personal configuration. See neovim.md for limits. No vix1 closure in default checks.

**Separate optional Git regression only:** `tests/workspace.py` takes the absolute packaged executable as its argument. It creates disposable repositories, stages files, commits and exercises snapshots, crash recovery and forks. Run only with explicit permission for those operations, never as part of default checks. The default non-repository test verifies checkpoints stay off and a fake turn leaves files untouched; it does not cover Git recovery.
