export const sections = [
  {
    title: "Play",
    pages: [
      ["/docs", "Getting started"],
      ["/docs/troubleshooting", "Troubleshooting"],
    ],
  },
  {
    title: "Host",
    pages: [["/docs/hosting", "Hosting a server"]],
  },
  {
    title: "Scripting",
    pages: [
      ["/docs/scripting", "Overview"],
      ["/docs/resources", "Your first resource"],
      ["/docs/scripting/manifest", "Resource manifest"],
      ["/docs/scripting/shared", "Shared API"],
      ["/docs/scripting/server", "Server API"],
      ["/docs/scripting/client", "Game API"],
      ["/docs/scripting/input", "Input"],
      ["/docs/scripting/hud", "HUD and menus"],
      ["/docs/scripting/web-pages", "Web pages"],
      ["/docs/scripting/events", "Events"],
      ["/docs/scripting/networking", "Networking and security"],
      ["/docs/scripting/examples", "Examples"],
      ["/docs/scripting/compatibility", "Lua compatibility"],
      ["/docs/scripting/functions", "Function index"],
    ],
  },
];

export const order = sections.flatMap((s) => s.pages);
