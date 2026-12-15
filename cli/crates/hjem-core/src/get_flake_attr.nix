flake: let
  # these will be set by rust variables
  hostname = "@@HOSTNAME@@";
  user = "@@USERNAME@@";
  attr = "@@ATTR@@";

  # split a string representation of a nix attribute path into a list of strings
  # "foo.bar.baz" -> [ "foo" "bar" "baz" ]
  splitString = x: builtins.filter builtins.isString (builtins.split "\\." x);

  #check all given attributes, if none exist throw
  try_or_throw = attrList: let
    value =
      builtins.foldl' (
        acc: elem:
          if acc != null
          then acc
          else let
            lenAttrPath = builtins.length elem;
            inner = n: s: (
              if n == lenAttrPath
              then s
              else
                (
                  let
                    attr = builtins.elemAt elem n;
                  in
                    if s ? ${attr}
                    then inner (n + 1) s.${attr}
                    else null
                )
            );
          in
            inner 0 flake
      )
      null
      attrList;
  in
    if value != null
    then
      #Add context here so store paths are built
      #same as NIX_EVAL_WITH_CONTEXT
      {
        inherit value;
        context = builtins.getContext (builtins.toJSON value);
      }
    else
      throw ''
        Failed to find an acceptable attribute to evalute
        checked: ${builtins.concatStringsSep "\n" (map (builtins.concatStringsSep ".") attrList)}
      '';
in
  if attr != "@@ATTR@@"
  then
    try_or_throw [
      (
        ["hjemConfigurations"]
        ++ (splitString attr)
        ++ [
          "config"
          "manifest"
        ]
      )
      (
        (splitString attr)
        ++ [
          "config"
          "manifest"
        ]
      )
      (splitString attr)
    ]
  #
  else
    try_or_throw [
      [
        "hjemConfigurations"
        "${user}@${hostname}"
        "config"
        "manifest"
      ]
      [
        "hjemConfigurations"
        "${user}"
        "config"
        "manifest"
      ]
    ]
