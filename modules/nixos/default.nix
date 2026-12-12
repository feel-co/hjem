rec {
  hjem = {
    imports = [
      hjem-lib
      ./base.nix
    ];
  };
  hjem-lib = {lib, ...}: {
    _module.args.hjem-lib = import ../../hjem-lib.nix {inherit lib;};
  };
  default = hjem;
}
