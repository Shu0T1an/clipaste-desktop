import React from "react";
import ReactDOM from "react-dom/client";
import "../design/tokens.css";
import { getWindowKind } from "./api/tauri";
import { App } from "./App";
import { SettingsApp } from "./components/SettingsApp";
import "./styles/app.css";
import "./styles/settings.css";

const kind = getWindowKind();

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>{kind === "settings" ? <SettingsApp /> : <App />}</React.StrictMode>
);
