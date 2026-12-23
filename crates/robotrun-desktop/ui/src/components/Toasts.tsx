import { CircleAlert, Info, X } from "lucide-react";
import { usePrefs } from "../prefs";
import { dismissToast, useStore } from "../store";

export function Toasts() {
  const level = usePrefs((p) => p.toasts);
  const toasts = useStore((s) => s.toasts).filter((t) => level === "all" || (level === "errors" && t.error));
  return (
    <div className="toasts" aria-live="polite">
      {toasts.map((toast) => (
        <div key={toast.id} className={`toast ${toast.error ? "error" : ""}`} role={toast.error ? "alert" : "status"}>
          {toast.error ? <CircleAlert size={16} /> : <Info size={16} />}
          <span className="text">{toast.text}</span>
          <button className="icon-btn" style={{ width: 20, height: 20 }} onClick={() => dismissToast(toast.id)}>
            <X size={12} />
          </button>
        </div>
      ))}
    </div>
  );
}
