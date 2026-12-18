self: { config, lib, pkgs, ... }:
let
  inherit (lib) mkOption types mapAttrs mapAttrsToList optionalAttrs;
  cfg = config.programs.koyori;
  option = type: default: mkOption { inherit type default; };
  optional = type: option (types.nullOr type) null;
  absolute = types.addCheck types.str (s: lib.hasPrefix "/" s && !lib.hasInfix "/../" s);
  runtimePath = types.addCheck absolute (s: !builtins.hasContext s && !lib.hasPrefix "/nix/store" s && builtins.match "/[^/]+(/[^/]+)*" s != null && !lib.hasInfix "/./" s);
  harness = types.submodule { options = {
    package = optional types.package;
    path = optional absolute;
  }; };
  gateway = types.submodule { options = {
    kind = mkOption {type = types.enum [ "openrouter" "bifrost" "chat" "messages" "responses" ];};
    keyFile = optional runtimePath;
    base = optional (types.strMatching "https?://[^@?#[:space:]]+");
    list_path = optional (types.strMatching "[a-zA-Z0-9._/-]+");
    health_path = optional (types.strMatching "[a-zA-Z0-9._/-]+");
    timeout_ms = optional types.ints.positive;
    idle_ms = optional types.ints.positive;
    probe_ms = optional types.ints.positive;
    models = option (types.attrsOf (types.attrsOf (types.either types.bool types.int))) {};
  }; };
  route = _: g: lib.filterAttrs (k: v: k != "keyFile" && v != null) g
    // optionalAttrs (g.keyFile != null) { key.file = g.keyFile; };
  adapter = name: h:
    if name != "claude" then throw "Only claude has a configurable executable"
    else if (h.path == null) == (h.package == null) then throw "Choose exactly one harness path or package"
    else { path = if h.path != null then h.path else lib.getExe h.package; };
  # Only tables and scalar values. JSON quotes are valid TOML basic strings.
  table = prefix: attrs: lib.concatStrings (mapAttrsToList (name: value:
    if builtins.isAttrs value then table (prefix + builtins.toJSON name + ".") value
    else "${prefix}${builtins.toJSON name} = ${builtins.toJSON value}\n"
  ) attrs);
  settings = cfg.settings;
  main = lib.recursiveUpdate settings (mapAttrs adapter cfg.harnesses) // { gateways = mapAttrs route cfg.gateways; };
in {
  options.programs.koyori = {
    enable = lib.mkEnableOption "koyori configuration only";
    package = option types.package self.packages.${pkgs.stdenv.hostPlatform.system}.default;
    settings = option (types.submodule {options = {
      mono = optional types.bool;
      vim = optional types.bool;
      harness = optional (types.enum [ "auto" "direct" "opencode" "dsh" "claude" "codex" "agy" "fake" ]);
      remote_interrupt = optional types.bool;
      remote_todo = optional types.bool;
      # false: every launch runs standalone instead of attaching to the service.
      service = optional types.bool;
      claude.model = optional types.str;
      docs = option (types.attrsOf (types.either types.str types.int)) {};
    };}) {};
    theme = option (types.attrsOf types.str) {};
    keybindings = option (types.attrsOf types.str) {};
    harnesses = option (types.attrsOf harness) {};
    gateways = option (types.attrsOf gateway) {};
  };
  config = lib.mkIf cfg.enable {
    xdg.configFile = {
      "koyori/config.toml".text = table "" (lib.filterAttrsRecursive (_: v: v != null) main);
    } // optionalAttrs (cfg.theme != {}) { "koyori/conf.d/20-theme.toml".text = table "base16." cfg.theme; }
      // optionalAttrs (cfg.keybindings != {}) { "koyori/conf.d/30-keys.toml".text = table "keys." cfg.keybindings; };
  };
}
