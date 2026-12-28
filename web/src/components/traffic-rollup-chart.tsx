import { BarChart } from "echarts/charts";
import { GridComponent, TooltipComponent } from "echarts/components";
import * as echarts from "echarts/core";
import { CanvasRenderer } from "echarts/renderers";
import { useEffect, useRef } from "react";
import type { TrafficRollupPoint } from "@/lib/api";
import { formatBytes } from "@/lib/utils";

echarts.use([BarChart, GridComponent, TooltipComponent, CanvasRenderer]);

function formatBucketAxisLabel(ts: string, granularity: "hour" | "day"): string {
  const date = new Date(ts);
  if (Number.isNaN(date.getTime())) {
    return granularity === "day" ? ts.slice(5, 10) || ts : ts.slice(11, 16) || ts;
  }
  if (granularity === "day") {
    return date.toLocaleDateString([], { month: "short", day: "numeric" });
  }
  return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
}

function formatBucketTooltipLabel(ts: string, granularity: "hour" | "day"): string {
  const date = new Date(ts);
  if (Number.isNaN(date.getTime())) {
    return ts;
  }
  if (granularity === "day") {
    return date.toLocaleDateString([], { year: "numeric", month: "short", day: "numeric" });
  }
  return date.toLocaleString([], {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

export function TrafficRollupChart({
  points,
  height = 176,
  granularity = "hour",
}: {
  points: TrafficRollupPoint[];
  height?: number;
  granularity?: "hour" | "day";
}) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const chartRef = useRef<echarts.ECharts | null>(null);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const instance = echarts.init(el, undefined, { renderer: "canvas" });
    chartRef.current = instance;

    const observer = new ResizeObserver(() => {
      instance.resize();
    });
    observer.observe(el);

    return () => {
      observer.disconnect();
      instance.dispose();
      chartRef.current = null;
    };
  }, []);

  useEffect(() => {
    const instance = chartRef.current;
    if (!instance) return;

    const reducedMotion =
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;

    const labels = points.map((p) => formatBucketAxisLabel(p.bucket_ts, granularity));
    const downData = points.map((p) => ({
      value: p.bytes_down,
      itemStyle: {
        borderRadius: p.bytes_up > 0 ? [0, 0, 0, 0] : [4, 4, 0, 0],
      },
    }));
    const upData = points.map((p) => p.bytes_up);

    instance.setOption(
      {
        animation: !reducedMotion,
        animationDuration: 420,
        animationEasing: "cubicOut",
        backgroundColor: "transparent",
        grid: {
          top: 12,
          right: 8,
          bottom: 24,
          left: 56,
          containLabel: false,
        },
        tooltip: {
          trigger: "axis",
          axisPointer: {
            type: "shadow",
            shadowStyle: {
              color: "rgba(110, 110, 110, 0.14)",
            },
          },
          backgroundColor: "#161616",
          borderColor: "rgba(110, 110, 110, 0.4)",
          borderWidth: 1,
          padding: [8, 10],
          textStyle: {
            color: "#FDFDFD",
            fontFamily: "Geist Mono, ui-monospace, SFMono-Regular, monospace",
            fontSize: 11,
          },
          formatter: (params: unknown) => {
            const list = Array.isArray(params) ? params : [];
            const first = list[0] as { dataIndex?: number } | undefined;
            const idx = first?.dataIndex ?? -1;
            const pt = idx >= 0 ? points[idx] : undefined;
            if (!pt) return "";
            const total = pt.bytes_down + pt.bytes_up;
            return [
              `<div style="font-family:Geist,sans-serif;font-weight:600;margin-bottom:6px;color:#FDFDFD">${formatBucketTooltipLabel(pt.bucket_ts, granularity)}</div>`,
              `<div style="display:flex;justify-content:space-between;gap:16px;margin-bottom:2px"><span style="color:#6E6E6E"><span style="display:inline-block;width:7px;height:7px;border-radius:2px;background:#007BB5;margin-right:6px"></span>Download</span><span>${formatBytes(pt.bytes_down)}</span></div>`,
              `<div style="display:flex;justify-content:space-between;gap:16px;margin-bottom:4px"><span style="color:#6E6E6E"><span style="display:inline-block;width:7px;height:7px;border-radius:2px;background:#6E6E6E;margin-right:6px"></span>Upload</span><span>${formatBytes(pt.bytes_up)}</span></div>`,
              `<div style="display:flex;justify-content:space-between;gap:16px;padding-top:4px;border-top:1px solid rgba(110,110,110,0.25);font-weight:600"><span style="color:#FDFDFD">Total</span><span style="color:#007BB5">${formatBytes(total)}</span></div>`,
            ].join("");
          },
        },
        xAxis: {
          type: "category",
          data: labels,
          axisLine: {
            lineStyle: {
              color: "rgba(110, 110, 110, 0.28)",
            },
          },
          axisTick: { show: false },
          axisLabel: {
            color: "#6E6E6E",
            fontFamily: "Geist Mono, ui-monospace, SFMono-Regular, monospace",
            fontSize: 10,
            margin: 8,
            hideOverlap: true,
          },
        },
        yAxis: {
          type: "value",
          splitNumber: 3,
          axisLine: { show: false },
          axisTick: { show: false },
          splitLine: {
            lineStyle: {
              color: "rgba(110, 110, 110, 0.18)",
              type: "dashed",
            },
          },
          axisLabel: {
            color: "#6E6E6E",
            fontFamily: "Geist Mono, ui-monospace, SFMono-Regular, monospace",
            fontSize: 10,
            formatter: (val: number) => (val === 0 ? "0" : formatBytes(val)),
          },
        },
        series: [
          {
            name: "Download",
            type: "bar",
            stack: "traffic",
            barMaxWidth: 28,
            barMinHeight: 2,
            itemStyle: {
              color: "#007BB5",
              borderRadius: [0, 0, 0, 0],
            },
            emphasis: {
              itemStyle: {
                color: "#0D8CC7",
              },
            },
            data: downData,
          },
          {
            name: "Upload",
            type: "bar",
            stack: "traffic",
            barMaxWidth: 28,
            itemStyle: {
              color: "#6E6E6E",
              borderRadius: [4, 4, 0, 0],
            },
            emphasis: {
              itemStyle: {
                color: "#8A8A8A",
              },
            },
            data: upData,
          },
        ],
      },
      true,
    );
  }, [points, granularity]);

  return <div ref={containerRef} className="w-full" style={{ height }} />;
}
