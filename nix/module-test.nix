{ self, pkgs }:
let
  inherit (pkgs) lib;
  evaluate = value: (lib.evalModules {
    specialArgs = {inherit pkgs;};
    modules = [ self.homeManagerModules.default {
      options.xdg.configFile = lib.mkOption { type = lib.types.attrs; default = {}; };
      config.programs.koyori = value;
    } ];
  }).config.xdg.configFile;
  sample = {
    enable = true;
    settings.mono = true;
    settings.vim = true;
    settings.harness = "claude";
    keybindings."<leader>ff" = "compose";
    theme = (builtins.fromTOML (builtins.readFile ../example.toml)).base16;
    harnesses.claude.package = pkgs.bashNonInteractive;
    gateways.demo = { kind = "openrouter"; keyFile = "/run/agenix/koyori-test"; };
  };
  files = evaluate sample;
  main = "koyori/config.toml";
  parse = value: builtins.fromTOML (builtins.unsafeDiscardStringContext (evaluate value).${main}.text);
  rejects = value: !(builtins.tryEval (builtins.deepSeq (evaluate ({enable=true;} // value)) true)).success;
  overlay = pkgs.extend self.overlays.default;
in
assert evaluate {} == {};
assert (parse sample).claude.path == lib.getExe pkgs.bashNonInteractive;
assert (parse sample).gateways.demo.key.file == sample.gateways.demo.keyFile;
assert (parse sample).vim && (parse sample).harness == "claude";
assert rejects { settings.harness = "gemini"; };
assert (parse {enable=true; settings.harness="dsh";}).harness == "dsh";
assert (parse {enable=true; settings.harness="opencode";}).harness == "opencode";
assert (parse {enable=true; settings.harness="direct";}).harness == "direct";
assert (parse {enable=true; harnesses.claude.path="/run/demo";}).claude.path == "/run/demo";
assert rejects { gateways.demo = {kind="chat";keyFile="/nix/store/unsafe";}; };
assert rejects { settings.gateways.demo.key = "invalid"; };
assert rejects { harnesses.claude = {package=pkgs.hello;path="/run/demo";}; };
assert rejects { gateways.demo = {kind="chat";key="invalid";}; };
pkgs.runCommand "koyori-module" {} ''
  export HOME=$TMPDIR/private XDG_CONFIG_HOME=$TMPDIR/config
  mkdir -p "$HOME" "$XDG_CONFIG_HOME/koyori/conf.d"
  ${lib.concatStringsSep "\n" (lib.mapAttrsToList (name: file: ''
    ln -s ${pkgs.writeText "sample.toml" file.text} "$XDG_CONFIG_HOME/${name}"
  '') files)}
  ${overlay.koyori}/bin/koyori routes | grep -F '"keyed":true'
  ${overlay.koyori}/bin/koyori harness-doctor | grep -F Nix-managed
  test "$(readlink ${overlay.koyori}/share/koyori/koyori.nvim)" = ${overlay.koyori-nvim}
  touch $out
''
