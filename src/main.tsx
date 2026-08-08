import ReactDOM from "react-dom/client";
import App from "./App";
import "./theme.css";

// 不用 StrictMode：其开发态双挂载会让"克隆配置"这类一次性草稿消费执行两次
ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(<App />);
