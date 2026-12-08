{
  description = "Luma desktop launcher and local search";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { nixpkgs, ... }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs { inherit system; };
      luma = pkgs.callPackage ./nix/package.nix { };
    in
    {
      lib.packageReleaseBinary = releaseBinary:
        pkgs.callPackage ./nix/package.nix { inherit releaseBinary; };

      packages.${system} = {
        inherit luma;
        default = luma;
      };
    };
}
