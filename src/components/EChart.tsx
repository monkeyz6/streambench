// echarts 封装：option 变更 setOption，主题变更 dispose 重建（原型 componentDidUpdate 同款），resize 自适应。
import * as echarts from "echarts";
import { useEffect, useRef } from "react";
import type { EOption } from "../charts";

export default function EChart(props: { option: EOption | null; height?: number; themeKey?: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const inst = useRef<echarts.ECharts | null>(null);

  useEffect(() => {
    // 主题切换：重建实例，清掉旧配色残留
    inst.current?.dispose();
    inst.current = null;
    if (ref.current && props.option) {
      inst.current = echarts.init(ref.current);
      inst.current.setOption(props.option);
    }
    return () => {
      inst.current?.dispose();
      inst.current = null;
    };
  }, [props.themeKey]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!props.option) return;
    if (!inst.current && ref.current) inst.current = echarts.init(ref.current);
    inst.current?.setOption(props.option, true);
  }, [props.option]);

  useEffect(() => {
    const onResize = () => inst.current?.resize();
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  return <div ref={ref} style={{ width: "100%", height: props.height ?? 230 }} />;
}
