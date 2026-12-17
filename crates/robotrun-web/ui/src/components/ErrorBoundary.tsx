import { Component, type ReactNode } from "react";
import { TriangleAlert } from "lucide-react";

/** Keeps one broken panel from blanking the whole window. */
export class ErrorBoundary extends Component<{ children: ReactNode; name: string }, { error: Error | null }> {
  state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="panel">
        <div className="empty">
          <TriangleAlert size={24} color="var(--fail)" />
          <strong>The {this.props.name} could not be drawn</strong>
          <span className="mono" style={{ fontSize: "var(--text-xs)" }}>
            {this.state.error.message}
          </span>
          <button className="btn sm" onClick={() => this.setState({ error: null })}>
            Try again
          </button>
        </div>
      </div>
    );
  }
}
