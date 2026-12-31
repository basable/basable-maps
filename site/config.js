// The page's configuration. `maps` is the public address of the maps
// bucket, where tiles/, fonts/, icons/, looks/ and regions/ are. Empty, it is derived
// from this page's own hostname the way the platform names a public bucket
// (`<name>.basable.dev` reads `<name>.public.s3.basable.dev`, and
// `<name>.basable.live` reads `<name>.public.s3.basable.live`; app.js has
// the names of before 2026-12-29 too);
// a page served elsewhere sets it here. `?maps=https://...` on the URL
// overrides it for a session.
//
// `named` is for a page that answers at a name of its own: the bucket's
// address by the page's hostname, read before the derivation and after
// `maps`. Live answers at maps.basable.com and its bucket at
// tiles.maps.basable.com (README.md, step 5); preview has no entry.
//
// `api` is where the API answers: static images and prints. Empty, it is
// this page's own origin, where the platform sends `/api/` to the app; a
// page served elsewhere sets the origin here, or `?api=https://...`.
window.BASABLE_MAPS = {
  maps: "",
  named: {
    "maps.basable.com": "https://tiles.maps.basable.com",
  },
  api: "",
};
