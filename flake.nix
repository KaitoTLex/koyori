{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/a349d4b3ce421fa2a68b233bf13609665ebf0884";
  inputs.crane.url = "github:ipetkov/crane/5b11710bb76ad7a97764dc630775a89d34d8c019";
  outputs = { self, nixpkgs, crane }:
    let each = f: nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (system:
      let pkgs = nixpkgs.legacyPackages.${system}; in
      assert pkgs.rustc.version == (builtins.fromTOML (builtins.readFile ./rust-toolchain.toml)).toolchain.channel;
      f pkgs (crane.mkLib pkgs));
      common = pkgs: {
        pname = "koyori"; version = "0.1.0";
        KOYORI_GIT = "${pkgs.gitMinimal}/bin/git";
        KOYORI_CURL = "${pkgs.curl}/bin/curl";
        KOYORI_CA = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
        src = pkgs.lib.cleanSourceWith { src = ./.; filter = path: type:
          type == "directory" || builtins.match ".*\\.(rs|toml|lock|py|txt|sql|kdl|lua)$" path != null; };
        nativeBuildInputs = [ pkgs.pkg-config ]; buildInputs = [ pkgs.sqlite ];
        cargoExtraArgs = "--locked --workspace";
      };
      args = p: c: (common p) // { cargoArtifacts = c.buildDepsOnly (common p); };
      outputsFor = p: self.packages.${p.stdenv.hostPlatform.system};
      plugin = p: p.runCommand "koyori.nvim-${(common p).version}" {} ''
        mkdir -p "$out"
        cp -r ${./koyori.nvim}/lua "$out/"
      '';
      package = p: c: c.buildPackage ((args p c) // {
        meta.mainProgram = "koyori";
        postInstall = ''
          mkdir -p "$out/share/koyori" "$out/share/man/man1"
          cp layouts/koyori.kdl "$out/share/koyori/"
          ln -s ${plugin p} "$out/share/koyori/koyori.nvim"
          cp ${./nix/koyori.1} "$out/share/man/man1/koyori.1"
          for tree in ${p.lib.concatStringsSep " " (p.callPackage ./nix/completions.nix {})}; do
            cp -r --no-preserve=mode "$tree/share/." "$out/share/"
          done
        '';
      });
      app = description: program: { type = "app"; meta = {inherit description;}; inherit program; };
    in {
      packages = each (p: c: rec { default = koyori; koyori = package p c; koyori-nvim = plugin p; });
      overlays.default = final: _: { inherit (outputsFor final) koyori koyori-nvim; };
      formatter = each (p: _: p.nixfmt);
      homeManagerModules.default = import ./nix/home.nix self;
      apps = each (p: _: let
        bin = "${(outputsFor p).default}/bin/koyori";
        script = name: text: "${p.writeShellScriptBin name text}/bin/${name}";
      in {
        default = app "koyori offline harness UI" bin;
        fullscreen = app "Open koyori in fullscreen kitty" (script "fullscreen" ''
          exec ${p.kitty}/bin/kitty --start-as=fullscreen ${bin} "$@"
        '');
        test-vix1 = app "Run outer PTY with a supplied vix1 executable" (script "test-vix1" ''
          set -eu
          editor=''${1:-''${VIX1_NVIM:-}}
          [[ $editor = /* && -x $editor ]] || { echo 'Supply the absolute vix1 nvim executable' >&2; exit 2; }
          export PATH=${p.lib.makeBinPath [p.bashNonInteractive p.coreutils p.python3]}
          exec python3 -B ${./.}/tests/embedded.py ${bin} "$editor" ${p.vimPlugins.toggleterm-nvim}
        '');
      });
      devShells = each (p: _: { default = p.mkShell {
        packages = with p; [ rustc cargo clippy rustfmt sqlite pkg-config python3 gitMinimal neovim-unwrapped ];
        inherit (common p) KOYORI_GIT KOYORI_CURL KOYORI_CA;
      }; });
      checks = each (p: c: let
        pkg = (outputsFor p).default;
        bin = "${pkg}/bin/koyori";
        nvim = "${p.neovim-unwrapped}/bin/nvim";
      in {
        default = pkg;
        fmt = c.cargoFmt { inherit (common p) src pname version; cargoExtraArgs = "--all"; };
        clippy = c.cargoClippy ((args p c) // {cargoClippyExtraArgs = "--all-targets -- -D warnings";});
        module = import ./nix/module-test.nix { inherit self; pkgs = p; };
        terminal = p.runCommand "koyori-pty" { nativeBuildInputs = [ p.python3 ]; } ''
          export HOME=$TMPDIR/private
          mkdir -m700 "$HOME"
          cd ${./.}/tests
          for suite in packaging terminal prompt direct claude acp codex dsh opencode switch questions mcp agents sessions service instructions overseers gateway composer vim keys; do
            python3 -B "$suite.py" ${bin}
          done
          python3 -B palette.py ${bin} ${nvim}
          python3 -B embedded.py ${bin} ${nvim}
          touch $out
        '';
        toggleterm = p.lib.makeOverridable ({ runtime }: p.runCommand "koyori-toggleterm" {
          nativeBuildInputs = [ p.python3 ];
        } ''
          export HOME=$TMPDIR/private
          mkdir -m700 "$HOME"
          python3 -B ${./.}/tests/embedded.py ${bin} ${nvim} ${runtime}
          touch $out
        '') { runtime = p.vimPlugins.toggleterm-nvim.src; };
      });
    };
}
