import { MainWindow } from "./components/MainWindow";
import { QuickWindow } from "./components/QuickWindow";

export function App() {
  const isQuick = window.location.hash === "#quick";
  return isQuick ? <QuickWindow /> : <MainWindow />;
}
