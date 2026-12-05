// Better Auth lists Next.js as an optional peer. pnpm links Web's Next.js into the
// copy Auth installs, so Auth's image carries Next.js, its compiler, and sharp.
// Neither app imports Better Auth's Next.js integration.
module.exports = {
  hooks: {
    readPackage(pkg) {
      if (pkg.name === "better-auth") {
        delete pkg.peerDependencies?.next;
        delete pkg.peerDependenciesMeta?.next;
      }
      return pkg;
    },
  },
};
