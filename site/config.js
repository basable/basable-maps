// The page's configuration. `maps` is the public address of the maps
// bucket, where tiles/, fonts/, icons/, looks/ and regions/ are. Empty, it is derived
// from this page's own hostname the way the platform names a public bucket
// (`<name>.<environment>.basable.com` reads `<name>.public.s3.<environment>.basable.com`);
// a custom domain for the bucket, or a page served elsewhere, sets it here.
// `?maps=https://...` on the URL overrides it for a session.
//
// `api` is where the API answers: static images and prints. Empty, it is
// this page's own origin, where the platform sends `/api/` to the app; a
// page served elsewhere sets the origin here, or `?api=https://...`.
window.BASABLE_MAPS = {
  maps: "",
  api: "",
};
