// The page's configuration. `maps` is the public address of the maps
// bucket, where tiles/, fonts/, icons/, looks/ and regions/ are. Empty, it is derived
// from this page's own hostname the way the platform names a public bucket
// (`<name>.<environment>.basable.com` reads `<name>.public.s3.<environment>.basable.com`);
// a custom domain for the bucket, or a page served elsewhere, sets it here.
// `?maps=https://...` on the URL overrides it for a session.
window.BASABLE_MAPS = {
  maps: "",
};
