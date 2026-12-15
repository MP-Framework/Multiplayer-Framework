import "./docs.css";
import Sidebar from "./Sidebar";
import Pager from "./Pager";
export default function DocsLayout({ children }) {
  return (
    <main className="wrap documentation">
      <Sidebar />
      <article className="guide">
        {children}
        <Pager />
      </article>
    </main>
  );
}
