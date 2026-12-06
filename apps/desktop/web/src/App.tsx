import { MainWindow } from "./components/MainWindow";
import { QuickWindow } from "./components/QuickWindow";
import { SnipWindow } from "./components/SnipWindow";
import { SubtitleWindow } from "./components/SubtitleWindow";

export function App() {
  if (window.location.hash === "#quick") return <QuickWindow />;
  if (window.location.hash === "#subtitle") return <SubtitleWindow />;
  if (window.location.hash === "#snip") return <SnipWindow />;
  return <MainWindow />;
}
