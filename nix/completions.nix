{ lib, writeTextDir }:
let
  commands = "service keys harness harness-doctor models routes doctor hello ls tail status inbox actions action help";
  flags = "--project --checkpoints --include-untracked --harness --trust-workspace --dangerously-skip-permissions --standalone --session --version --help";
  words = "${commands} ${flags}";
in [
    (writeTextDir "share/bash-completion/completions/koyori" ''
      complete -W '${words}' koyori
    '')
    (writeTextDir "share/zsh/site-functions/_koyori" ''
      #compdef koyori
      _arguments '*:command or option:(${words})'
    '')
    (writeTextDir "share/fish/vendor_completions.d/koyori.fish" ''
      complete -c koyori -f -a '${commands}'
      ${lib.concatMapStringsSep "\n" (arg: "complete -c koyori -l ${lib.removePrefix "--" arg}") (lib.splitString " " flags)}
    '')
  ]
