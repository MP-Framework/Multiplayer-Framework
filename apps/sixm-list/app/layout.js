import "@fontsource-variable/inter/index.css";
import "@fontsource/barlow-condensed/latin-700-italic.css";
import "./style.css";
import "./site.css";
import { Header, Brand } from "./Navigation";
import Link from "next/link";

export const metadata = {
  title: {
    default: "MP Framework — Community multiplayer",
    template: "%s · MP Framework",
  },
  description:
    "Play together on community servers, host a private session or build your own game modes with MP Framework.",
};

export default function Layout({ children }) {
  return (
    <html lang="en">
      <body>
        <Header />
        {children}
        <div className="end">
          <div className="wrap">
            <Brand />
            <Link href="/servers">Servers</Link>
            <Link href="/docs">Documentation</Link>
            <Link href="/docs/troubleshooting">Support</Link>
            <a href="https://github.com/MP-Framework/Multiplayer-Framework/issues" rel="noopener">
              Report an issue
            </a>
            <a href="https://github.com/MP-Framework/Multiplayer-Framework" rel="noopener">
              Source code
            </a>
          </div>
        </div>
      </body>
    </html>
  );
}
