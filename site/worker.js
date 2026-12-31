// Site worker: the landing page and guides, plus a proxy for the cloud worker
// (viewer at /a, API at /v1/, /s/, /report/, /u/, /admin/). Both workers claim
// shoebox.dpkp.dev; the custom domain alone serves the site, so the viewer
// paths and its assets are forwarded here to the cloud worker.
export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const ref = request.headers.get("Referer") || "";
    const proxy = /^\/(a$|viewer\.js|zip\.js|pkg\/|pkg-live\/|v1\/|s\/|report\/|u\/|admin\/)/.test(url.pathname)
      || (url.pathname === "/style.css" && ref.endsWith("/a"));
    if (proxy) {
      const target = new URL(url.pathname + url.search, "https://shoebox.h4wke.workers.dev");
      return fetch(target, request);
    }
    return env.ASSETS.fetch(request);
  },
};
