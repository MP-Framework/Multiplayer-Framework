"use client";
import { useState, useEffect } from "react";
import { usePathname } from "next/navigation";
import Link from "next/link";
import { ArrowUpRight, ChevronDown } from "lucide-react";
import { sections } from "./nav";

export default function Sidebar() {
  const path = usePathname();
  const [open, setOpen] = useState(false);
  useEffect(() => setOpen(false), [path]);
  const current = sections
    .flatMap((s) => s.pages)
    .find(([url]) => url === path);
  return (
    <aside className="docnav">
      <button
        className="docToggle"
        aria-expanded={open}
        aria-controls="docLinks"
        onClick={() => setOpen(!open)}
      >
        <span>{current ? current[1] : "Documentation"}</span>
        <ChevronDown />
      </button>
      <nav
        id="docLinks"
        aria-label="Documentation"
        className={open ? "show" : ""}
      >
        {sections.map((section) => (
          <div className="docGroup" key={section.title}>
            <div className="eyebrow">{section.title}</div>
            {section.pages.map(([url, label]) => (
              <Link
                href={url}
                key={url}
                aria-current={path === url ? "page" : undefined}
              >
                {label}
              </Link>
            ))}
          </div>
        ))}
        <Link className="out" href="/servers">
          Browse servers <ArrowUpRight />
        </Link>
      </nav>
    </aside>
  );
}
