export default {
  devIndicators: false,
  poweredByHeader: false,
  // The site used to be plain files: keep old links working.
  async redirects() {
    return [
      { source: "/welcome.html", destination: "/", permanent: true },
      { source: "/index.html", destination: "/servers", permanent: true },
    ];
  },
};
