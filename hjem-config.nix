{
  specialArgs ? {},
  modules,
  nixpkgs ? null,
  pkgs ? null,
  lib ? (
    if pkgs != null
    then pkgs.lib
    else if nixpkgs != null
    then import (nixpkgs + /lib)
    else null # we will throw because of this at the next assert
  ),
}:
assert ((pkgs != null) != (nixpkgs != null))
|| throw ''
  "Hjem: You must provide one of 'nixpkgs' or 'pkgs' to 'hjem.lib.hjemConfig'. But not both"
''; let
  usingPkgs = pkgs != null;
  evaled = lib.evalModules {
    class = "hjem";
    specialArgs = assert lib.assertMsg (!specialArgs ? pkgs) ''
      Hjem: Do not pass 'pkgs' to 'specialArgs' of 'hjem.lib.hjemConfig',
      instead pass 'pkgs' to 'hjem.lib.hjemConfig' directly
    '';
    assert lib.assertMsg (!specialArgs ? lib) ''
      Hjem: Do not pass 'lib' to 'specialArgs' of 'hjem.lib.hjemConfig',
      instead pass 'lib' to 'hjem.lib.hjemConfig' directly
    '';
    #there's a bunch of other ways to foot-gun but if you do it that's on you
      specialArgs
      // {
        nixpkgs_path =
          if usingPkgs
          then pkgs.path
          else nixpkgs;
        modulesPath = toString ./modules;
        hjem-lib = import ./hjem-lib.nix {inherit lib;};
      };
    modules =
      (lib.optional (!usingPkgs) (import ./modules/standalone/nixpkgs.nix nixpkgs))
      ++ (lib.optionals usingPkgs [
        ./modules/standalone/readonly_nixpkgs.nix
        {
          nixpkgs.pkgs = pkgs;
        }
      ])
      ++ [
        {
          _module.args = let
            throw_on_read = name:
              lib.mkDefault (throw ''
                Hjem: Attempted to use 'specialArgs.${name}'.
                Hjem standalone has no access to these variables.

                Hint: You may pass it yourself via 'hjem.lib.hjemConfig { specialArgs.${name} = ...'
              '');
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
  baseSystemAssertWarn evaled
