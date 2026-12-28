import { Component, type ErrorInfo, type ReactNode } from "react";
import { restoreAllDisplays } from "../lib/api";

interface Props {
  children: ReactNode;
}

interface State {
  hasError: boolean;
  message: string;
}

export class ErrorBoundary extends Component<Props, State> {
  state: State = { hasError: false, message: "" };

  static getDerivedStateFromError(error: Error): State {
    return { hasError: true, message: error.message || "Unexpected UI error" };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("DisplayControl UI error:", error, info);
  }

  render() {
    if (!this.state.hasError) return this.props.children;
    return (
      <div className="modal-backdrop">
        <div className="modal-card">
          <h2 className="modal-title">DisplayControl Recovery</h2>
          <p className="modal-desc">
            The interface encountered an unexpected error ({this.state.message}). Your
            background display safety watcher is still running.
          </p>
          <div className="modal-actions">
            <button
              className="btn btn-hud-danger"
              onClick={() => {
                void restoreAllDisplays("ErrorBoundary").finally(() => window.location.reload());
              }}
            >
              Restore All Displays &amp; Reload
            </button>
          </div>
        </div>
      </div>
    );
  }
}
