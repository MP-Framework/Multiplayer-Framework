import { Download as Icon } from "lucide-react";

const repo = "MP-Framework/Multiplayer-Framework";
const releases = `https://github.com/${repo}/releases`;

export default async function Download({ server = false }) {
  const file = server ? "sixm-server-p11.zip" : "sixm-mod-p11.zip";
  const type = server ? "server" : "client";
  let available = false;
  try {
    const response = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, {
      next: { revalidate: 300 },
      signal: AbortSignal.timeout(5000),
    });
    if (response.ok) {
      const { assets } = await response.json();
      available = assets.some((a) => a.name === file && a.state === "uploaded" && a.size > 0);
    }
  } catch {
    // Keep the releases page reachable when GitHub's API is unavailable.
  }

  return (
    <a className="action" href={available ? `${releases}/latest/download/${file}` : releases}>
      <Icon />
      {available ? `Download ${type} · p11` : `Check ${type} releases`}
    </a>
  );
}
