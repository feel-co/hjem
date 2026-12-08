{
  config,
  hjem-lib,
  lib,
  ...
}: {
  options = {
    manifest = lib.mkOption {
      type = lib.types.attrsOf lib.types.anything;
      readOnly = true;
      internal = true;
    };
  };
  config = {
    manifest = {
      version = 3;
      files =
        builtins.concatMap
        (lib.flip lib.pipe [
          builtins.attrValues
          (builtins.filter (x: x.enable))
          (map hjem-lib.fileToJson)
        ])
        [
          config.files
          config.xdg.cache.files
          config.xdg.config.files
          config.xdg.data.files
          config.xdg.state.files
        ];
    };
  };
}
