{
  inputs.nixpkgs.url = "https://channels.nixos.org/nixos-unstable/nixexprs.tar.zst";

  outputs = {
    self,
    nixpkgs,
    ...
  }: let
    # We should only specify the modules Hjem explicitly supports, or we risk
    # allowing not-so-defined behaviour. For example, adding nix-systems should
    # be avoided, because it allows specifying systems Hjem is not tested on.
    forAllSystems = nixpkgs.lib.genAttrs ["x86_64-linux" "aarch64-linux" "aarch64-darwin"];
    finix = (import ./npins).finix;
    pkgsFor = system: nixpkgs.legacyPackages.${system};
  in {
    nixosModules = import ./modules/nixos;
    darwinModules = import ./modules/nix-darwin;
    finixModules = import ./modules/finix;

    packages = forAllSystems (system:
      import ./internal/packages.nix {
        inherit nixpkgs;
        hjemModule = self.nixosModules.default;
        pkgs = pkgsFor system;
      });

    checks = forAllSystems (system:
      import ./internal/checks.nix {
        inherit self;
        pkgs = pkgsFor system;
      }
      // import ./internal/finix-checks.nix {
        inherit self finix;
        pkgs = pkgsFor system;
      });

    devShells = forAllSystems (system: {
      default = import ./internal/shell.nix (pkgsFor system);
      rust = import ./internal/rust-shell.nix (pkgsFor system);
    });

    formatter =
      forAllSystems (system:
        import ./internal/formatter.nix (pkgsFor system));

    hjem-lib =
      (import ./lib.nix {
        inherit (nixpkgs) lib;
      })
      # allow using a different lib
      // {
        __functor = _: x: import ./lib.nix {inherit x;};
      };
    lib.
      hjemConfig = {
      specialArgs ? {},
      modules,
      nixpkgs ? null,
      pkgs ? null,
      lib ? (
        if pkgs != null
        then pkgs.lib
        else if nixpkgs != null
        then import (nixpkgs + /lib)
        #TODO:reword
        else throw ''hjem: you must provide either nixpkgs or pkgs''
      ),
    }:
    #todo: message
      assert lib.assertMsg (lib.xor (pkgs == null) (nixpkgs == null)) ''
        you can only define nixpkgs or pkgs
      ''; let
        evaled = lib.evalModules {
          class = "hjem";
          #TODO word correctly
          specialArgs = assert lib.assertMsg (!specialArgs?pkgs) ''
            Do not pass pkgs to specialArgs
          '';
          assert lib.assertMsg (!specialArgs?lib) ''
            Do not pass lib to specialArgs
          '';
          #there's a bunch of other ways to foot-gun but if you do it that's on you
            specialArgs
            // {
              nixpkgs_path =
                if pkgs != null
                then pkgs.path
                else if nixpkgs != null
                then nixpkgs
                #TODO:message
                else throw "this shouldn't be possible";
              modulesPath = toString ./modules;
              hjem-lib = import ./lib.nix {inherit lib;};
            };
          modules =
            (lib.optional (pkgs == null) (import ./modules/standalone/nixpkgs.nix nixpkgs))
            ++ (lib.optionals (pkgs != null) [
              ./modules/standalone/readonly_nixpkgs.nix
              {
                nixpkgs.pkgs = pkgs;
              }
            ])
            ++ [
              {
                _module.args = let
                  #TODO word correctly
                  throw_on_read = name: lib.mkDefault (throw "specialArgs.${name}, bad!");
                in {
                  osOptions = throw_on_read "osOptions";
                  osConfig = throw_on_read "osConfig";
                  utils = throw_on_read "utils";
                };
              }
              ./modules/common/user.nix
              ./modules/standalone/default.nix
            ]
            ++ modules;
        };

        failedAssertions = map (x: x.message) (builtins.filter (x: !x.assertion) evaled.config.assertions);
        baseSystemAssertWarn =
          if failedAssertions != []
          then throw "\nFailed assertions:\n${lib.concatMapStrings (x: "- ${x}") failedAssertions}"
          else lib.showWarnings evaled.config.warnings;
      in
        #TODO return this to evaled.config so you can use the repl to inspect stuff
        # this might require modifying the hjem cli
        baseSystemAssertWarn evaled.config.manifest;
  };
}
