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
    inherit (import ./npins) finix;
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

    cli-checks = forAllSystems (system: let
      pkgs = import nixpkgs {
        inherit system;
        overlays = [(final: _: {hjem = self.packages.${final.stdenv.system}.hjem;})];
      };
    in
      import ./internal/checks.nix {
        inherit pkgs self;
      }
      // import ./internal/finix-checks.nix {
        inherit pkgs self finix;
      });

    devShells = forAllSystems (system: {
      default = import ./internal/shell.nix (pkgsFor system);
      rust = import ./internal/rust-shell.nix (pkgsFor system);
    });

    formatter =
      forAllSystems (system:
        import ./internal/formatter.nix (pkgsFor system));

    hjem-lib =
      (import ./hjem-lib.nix {
        inherit (nixpkgs) lib;
      })
      # allow using a different lib
      // {
        __functor = _: x: import ./hjem-lib.nix {inherit x;};
      };

    lib.hjemConfig = import ./hjem-config.nix;
  };
}
