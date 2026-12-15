"use client";
import { useState, useEffect } from "react";
import { Check, Copy } from "lucide-react";
export default function Code({ children }) {
  const [state, set] = useState("");
  useEffect(() => {
    if (state) {
      const timer = setTimeout(() => set(""), 2400);
      return () => clearTimeout(timer);
    }
  }, [state]);
  return (
    <div className="snippet">
      <pre>{children}</pre>
      <button
        aria-label="Copy code"
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(children);
            set("Copied");
          } catch {
            set("Select text to copy");
          }
        }}
      >
        {state === "Copied" ? <Check /> : <Copy />}
      </button>
      {state && <small role="status">{state}</small>}
    </div>
  );
}
