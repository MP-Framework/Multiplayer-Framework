"use client";
import { useState } from "react";
import { usePathname } from "next/navigation";
import Link from "next/link";
import { ArrowUpRight, Menu, X } from "lucide-react";

export function Brand() {
  return (
    <Link className="brand" href="/" aria-label="MP Framework home">
      <svg viewBox="0 0 122 60" aria-hidden="true">
        <path
          fill="currentColor"
          d="M0 60 12 0H28L35 25 52 0H69L57 60H41L48 27 30 51 21 27 15 60ZM63 60 75 0H111L122 13 118 33 104 44H82L79 60ZM85 30H100L103 27 105 17 102 14H88Z"
        />
      </svg>
      MP<span>Framework</span>
    </Link>
  );
}

export function Header() {
  const path = usePathname();
  const [open, setOpen] = useState(false);
  return (
    <header
      onKeyDown={(e) => {
        if (e.key === "Escape") setOpen(false);
      }}
    >
      <nav
        className="wrap"
        aria-label="Main"
        onClick={(e) => {
          if (e.target.closest("a")) setOpen(false);
        }}
      >
        <Brand />
        <div className={"navlinks" + (open ? " show" : "")} id="navigation">
          {Object.entries({
            "/": "Home",
            "/servers": "Servers",
            "/docs": "Docs",
            "/#faq": "FAQ",
          }).map(([href, label]) => (
            <Link
              key={href}
              href={href}
              aria-current={
                path === href || (href === "/docs" && path.startsWith("/docs/"))
                  ? "page"
                  : undefined
              }
            >
              {label}
            </Link>
          ))}
        </div>
        <Link className="action compact" href="/docs">
          Get started <ArrowUpRight />
        </Link>
        <button
          className="menu"
          aria-label="Menu"
          aria-controls="navigation"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {open ? <X /> : <Menu />}
        </button>
      </nav>
    </header>
  );
}
