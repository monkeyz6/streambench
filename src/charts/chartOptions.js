/* StreamBench 图表配置 —— 前端页面与导出 HTML 报告共用同一份。
   约束：无 import/export 的经典脚本（会被 Rust 模板 include_str! 内联为 <script>），
   结尾挂载 globalThis.SBCharts。函数签名见 src/charts/index.ts（SBChartsApi）。
   配色/字体基因来自原型 runtime.js 的 initCharts/initCmpCharts。 */
'use strict';

(function () {
  var MONO = 'JetBrains Mono';

  function palette(theme) {
    var dark = !!(theme && theme.dark);
    return {
      dark: dark,
      ink: dark ? '#f2f3f8' : '#1a1c2e',
      mut: dark ? '#9fa3b8' : '#9094ab',
      grid: dark ? 'rgba(255,255,255,.09)' : 'rgba(26,28,46,.08)',
      gA: dark ? '#ff7a2f' : '#f07524',
      gC: '#ffb45c',
      gD: dark ? '#ff8a3d' : '#cf5b10',
      gT: dark ? '255,138,61' : '240,117,36',
      gS: dark ? '224,122,46' : '207,91,16',
      bad: dark ? '#f0566a' : '#d3453a',
      blue: '#2f7fd1',
      errCols: ['#ffb340', '#c2483e', '#8ba194', '#40d2ff', '#8b7cf6', '#2fd4b2', '#d94f68', '#63687f'],
    };
  }

  function cmpPalette(theme) {
    return theme && theme.dark
      ? ['#ff8a3d', '#8b7cf6', '#2fd4b2', '#ffc94d', '#f65e7a', '#4db8ff']
      : ['#e0621a', '#6d5ce6', '#0fa88a', '#d99a16', '#d94f68', '#2b8fd8'];
  }

  function axis(p) {
    return {
      axisLine: { lineStyle: { color: p.grid } },
      axisLabel: { color: p.mut, fontSize: 10, fontFamily: MONO },
      splitLine: { lineStyle: { color: p.grid } },
    };
  }

  function merge(base, extra) {
    var out = {};
    var k;
    for (k in base) out[k] = base[k];
    for (k in extra) out[k] = extra[k];
    return out;
  }

  function legend(p) {
    return { top: 0, left: 0, itemWidth: 14, itemHeight: 8, textStyle: { color: p.mut, fontSize: 10.5 } };
  }

  function grad(p) {
    return {
      type: 'linear', x: 0, y: 0, x2: 0, y2: 1,
      colorStops: [{ offset: 0, color: p.gA }, { offset: 1, color: p.gC }],
    };
  }

  function zoom() {
    return [{ type: 'inside' }, { type: 'slider', height: 14, bottom: 2 }];
  }

  function fmt1(v) {
    return v == null ? '—' : Math.round(v * 10) / 10;
  }

  // ---------------- 单报告 ----------------

  // ① TTFT 分布直方图 + 分位数标线
  function buildTtftHistOption(report, theme) {
    var p = palette(theme);
    var h = report.ttftHist;
    if (!h) return { title: { text: '无流式样本', textStyle: { color: p.mut, fontSize: 12 }, left: 'center', top: 'middle' } };
    var step = h.bins.length > 1 ? h.bins[1] - h.bins[0] : 1;
    function binIdx(v) {
      var i = Math.floor((v - h.bins[0]) / step);
      return Math.max(0, Math.min(h.bins.length - 1, i));
    }
    return {
      grid: { left: 44, right: 12, top: 26, bottom: 26 },
      tooltip: {},
      xAxis: merge({ type: 'category', data: h.bins.map(function (b) { return Math.round(b) + ''; }), name: 'ms', nameTextStyle: { color: p.mut } }, axis(p)),
      yAxis: merge({ type: 'value' }, axis(p)),
      series: [{
        type: 'bar',
        data: h.counts,
        itemStyle: { color: grad(p), borderRadius: [4, 4, 0, 0] },
        markLine: {
          symbol: 'none',
          lineStyle: { color: p.bad },
          label: { color: p.bad, fontSize: 10, fontFamily: MONO },
          data: [
            { xAxis: binIdx(h.p50) + '', name: 'P50', label: { formatter: 'P50' } },
            { xAxis: binIdx(h.p99) + '', name: 'P99', label: { formatter: 'P99' } },
          ],
        },
      }],
    };
  }

  // ② TTFT / E2E 随时间散点（长尾观察）
  function buildScatterOption(report, theme) {
    var p = palette(theme);
    var ttft = [], e2e = [];
    (report.scatter || []).forEach(function (s) {
      var t = s.tMs / 1000;
      if (s.ttftMs != null) ttft.push([t, s.ttftMs]);
      e2e.push([t, s.e2eMs, s.ok ? 1 : 0]);
    });
    return {
      grid: { left: 48, right: 12, top: 30, bottom: 40 },
      tooltip: {},
      legend: legend(p),
      dataZoom: zoom(),
      xAxis: merge({ type: 'value', name: 's', nameTextStyle: { color: p.mut } }, axis(p)),
      yAxis: merge({ type: 'value', name: 'ms', nameTextStyle: { color: p.mut } }, axis(p)),
      series: [
        { name: 'TTFT', type: 'scatter', data: ttft, symbolSize: 4, itemStyle: { color: 'rgba(' + p.gS + ',.55)' } },
        {
          name: 'E2E', type: 'scatter', data: e2e, symbolSize: 4,
          itemStyle: {
            color: function (d) { return d.data[2] ? 'rgba(47,127,209,.35)' : p.bad; },
          },
        },
      ],
    };
  }

  // ③ 实际 RPM & RPS 曲线（叠期望 RPM 参考线）
  function buildRateOption(report, theme) {
    var p = palette(theme);
    var t = (report.rateSeries || []).map(function (s) { return Math.round(s.tS) + 's'; });
    var opt = {
      grid: { left: 48, right: 48, top: 30, bottom: 40 },
      tooltip: { trigger: 'axis' },
      legend: legend(p),
      dataZoom: zoom(),
      xAxis: merge({ type: 'category', data: t }, axis(p)),
      yAxis: [
        merge({ type: 'value', name: 'rpm', nameTextStyle: { color: p.mut } }, axis(p)),
        merge({ type: 'value', name: 'rps', nameTextStyle: { color: p.mut }, splitLine: { show: false } }, axis(p)),
      ],
      series: [
        {
          name: '实际 RPM', type: 'line', smooth: true, symbol: 'none',
          data: (report.rateSeries || []).map(function (s) { return fmt1(s.rpm); }),
          lineStyle: { color: p.gD, width: 2.5 },
          areaStyle: { color: { type: 'linear', x: 0, y: 0, x2: 0, y2: 1, colorStops: [{ offset: 0, color: 'rgba(' + p.gT + ',.28)' }, { offset: 1, color: 'rgba(' + p.gT + ',0)' }] } },
        },
        {
          name: '投放 RPM', type: 'line', smooth: true, symbol: 'none',
          data: (report.rateSeries || []).map(function (s) { return fmt1(s.dispatchRpm); }),
          lineStyle: { color: p.mut, width: 1.5, type: 'dashed' },
        },
        {
          name: 'RPS', type: 'line', yAxisIndex: 1, smooth: true, symbol: 'none',
          data: (report.rateSeries || []).map(function (s) { return fmt1(s.rps); }),
          lineStyle: { color: p.blue, width: 1.5 },
        },
      ],
    };
    var expected = report.run && report.run.expectedRpm;
    if (expected) {
      opt.series[0].markLine = {
        symbol: 'none',
        lineStyle: { color: p.gC, type: 'dashed' },
        label: { color: p.gC, fontFamily: MONO, fontSize: 10, formatter: '期望 ' + expected },
        data: [{ yAxis: expected }],
      };
    }
    return opt;
  }

  // ④ 在途并发曲线
  function buildInflightOption(report, theme) {
    var p = palette(theme);
    return {
      grid: { left: 44, right: 12, top: 26, bottom: 26 },
      tooltip: { trigger: 'axis' },
      xAxis: merge({ type: 'category', data: (report.inflightSeries || []).map(function (s) { return Math.round(s.tS) + 's'; }) }, axis(p)),
      yAxis: merge({ type: 'value' }, axis(p)),
      series: [{
        name: '在途并发', type: 'line', step: 'middle', symbol: 'none',
        data: (report.inflightSeries || []).map(function (s) { return s.v; }),
        lineStyle: { color: p.blue, width: 2 },
        areaStyle: { color: 'rgba(47,127,209,.12)' },
      }],
    };
  }

  // ⑤a 成功/失败堆叠时间图
  function buildOutcomeOption(report, theme) {
    var p = palette(theme);
    return {
      grid: { left: 44, right: 12, top: 30, bottom: 26 },
      tooltip: { trigger: 'axis' },
      legend: legend(p),
      xAxis: merge({ type: 'category', data: (report.outcomeSeries || []).map(function (s) { return Math.round(s.tS) + 's'; }) }, axis(p)),
      yAxis: merge({ type: 'value' }, axis(p)),
      series: [
        { name: '成功', type: 'bar', stack: 'o', barMaxWidth: 14, itemStyle: { color: grad(p) }, data: (report.outcomeSeries || []).map(function (s) { return s.ok; }) },
        { name: '失败', type: 'bar', stack: 'o', barMaxWidth: 14, itemStyle: { color: p.bad }, data: (report.outcomeSeries || []).map(function (s) { return s.fail; }) },
      ],
    };
  }

  // ⑤b 错误类别环形
  function buildErrorPieOption(report, theme) {
    var p = palette(theme);
    var data = (report.errorBreakdown || []).map(function (e, i) {
      return { name: e.name, value: e.count, itemStyle: { color: p.errCols[i % p.errCols.length] } };
    });
    if (!data.length) {
      return { title: { text: '无失败请求 ✓', textStyle: { color: p.mut, fontSize: 12 }, left: 'center', top: 'middle' } };
    }
    return {
      tooltip: {},
      legend: { bottom: 0, textStyle: { color: p.mut, fontSize: 10 } },
      series: [{ type: 'pie', radius: ['45%', '68%'], center: ['50%', '44%'], label: { show: false }, data: data }],
    };
  }

  // ⑥ token 吞吐曲线
  function buildTokensOption(report, theme) {
    var p = palette(theme);
    return {
      grid: { left: 52, right: 12, top: 26, bottom: 40 },
      tooltip: { trigger: 'axis' },
      dataZoom: zoom(),
      xAxis: merge({ type: 'category', data: (report.tokensSeries || []).map(function (s) { return Math.round(s.tS) + 's'; }) }, axis(p)),
      yAxis: merge({ type: 'value', name: 'tok/s', nameTextStyle: { color: p.mut } }, axis(p)),
      series: [{
        name: 'tokens/s', type: 'line', smooth: true, symbol: 'none',
        data: (report.tokensSeries || []).map(function (s) { return s.v; }),
        lineStyle: { color: p.gA, width: 2.2 },
        areaStyle: { color: { type: 'linear', x: 0, y: 0, x2: 0, y2: 1, colorStops: [{ offset: 0, color: 'rgba(' + p.gT + ',.22)' }, { offset: 1, color: 'rgba(' + p.gT + ',0)' }] } },
      }],
    };
  }

  // ⑦ 流式 vs 非流式分组柱状
  function buildStreamVsOption(report, theme) {
    var p = palette(theme);
    var rows = report.streamVs;
    if (!rows || !rows.length) return null;
    return {
      grid: { left: 48, right: 12, top: 30, bottom: 50, containLabel: true },
      tooltip: {},
      legend: legend(p),
      xAxis: merge({ type: 'category', data: rows.map(function (r) { return r.metric; }), axisLabel: { color: p.mut, fontSize: 9.5, interval: 0, rotate: 18 } }, axis(p)),
      yAxis: merge({ type: 'log', logBase: 10, min: 0.1 }, axis(p)),
      series: [
        { name: '流式', type: 'bar', barMaxWidth: 22, itemStyle: { color: grad(p), borderRadius: [4, 4, 0, 0] }, data: rows.map(function (r) { return fmt1(r.stream); }) },
        { name: '非流式', type: 'bar', barMaxWidth: 22, itemStyle: { color: p.blue, borderRadius: [4, 4, 0, 0] }, data: rows.map(function (r) { return fmt1(r.nonStream); }) },
      ],
    };
  }

  // ---------------- 对比报告 ----------------

  function buildCmpTtftOverlayOption(cmp, theme) {
    var p = palette(theme);
    var o = cmp.ttftOverlay;
    if (!o) return null;
    var pal = cmpPalette(theme);
    return {
      grid: { left: 40, right: 14, top: 52, bottom: 26 },
      tooltip: { trigger: 'axis' },
      legend: legend(p),
      xAxis: merge({ type: 'category', data: o.bins.map(function (b) { return Math.round(b) + ''; }), name: 'ms', nameTextStyle: { color: p.mut } }, axis(p)),
      yAxis: merge({ type: 'value' }, axis(p)),
      series: o.series.map(function (s, i) {
        return {
          name: s.tag, type: 'line', data: s.values, smooth: true, symbol: 'none',
          lineStyle: { color: pal[i], width: 2.2 }, areaStyle: { color: pal[i], opacity: 0.08 },
        };
      }),
    };
  }

  function buildCmpPercentileOption(cmp, theme) {
    var p = palette(theme);
    var pal = cmpPalette(theme);
    return {
      grid: { left: 44, right: 14, top: 52, bottom: 26, containLabel: true },
      tooltip: {},
      legend: legend(p),
      xAxis: merge({ type: 'category', data: ['P50', 'P90', 'P95', 'P99'] }, axis(p)),
      yAxis: merge({ type: 'value', axisLabel: { color: p.mut, fontSize: 10, fontFamily: MONO, formatter: '{value}ms' } }, axis(p)),
      series: (cmp.percentileGroups || []).map(function (s, i) {
        return { name: s.tag, type: 'bar', barMaxWidth: 26, itemStyle: { color: pal[i], borderRadius: [4, 4, 0, 0] }, data: s.values.map(Math.round) };
      }),
    };
  }

  function buildCmpRateOption(cmp, theme) {
    var p = palette(theme);
    var rates = (cmp.successRates || []).map(function (v) { return v == null ? null : Math.round(v * 10) / 10; });
    var minRate = 80;
    rates.forEach(function (v) { if (v != null && v < minRate) minRate = Math.floor(v / 10) * 10; });
    return {
      grid: { left: 44, right: 44, top: 52, bottom: 26, containLabel: true },
      tooltip: {},
      legend: legend(p),
      xAxis: merge({ type: 'category', data: cmp.displayTags, axisLabel: { color: p.mut, fontSize: 9.5, interval: 0 } }, axis(p)),
      yAxis: [
        merge({ type: 'value', min: minRate, max: 100, axisLabel: { color: p.mut, fontSize: 10, fontFamily: MONO, formatter: '{value}%' } }, axis(p)),
        merge({ type: 'value', axisLabel: { color: p.mut, fontSize: 10, fontFamily: MONO, formatter: '{value}rpm' }, splitLine: { show: false } }, axis(p)),
      ],
      series: [
        { name: '成功率', type: 'bar', barMaxWidth: 34, data: rates, itemStyle: { color: grad(p), borderRadius: [4, 4, 0, 0] } },
        { name: '实际 RPM', type: 'line', yAxisIndex: 1, data: (cmp.actualRpms || []).map(function (v) { return v == null ? null : Math.round(v); }), symbol: 'circle', symbolSize: 7, lineStyle: { color: p.blue, width: 2.2 }, itemStyle: { color: p.blue } },
      ],
    };
  }

  function buildCmpTokenRateOption(cmp, theme) {
    var p = palette(theme);
    var pal = cmpPalette(theme);
    return {
      grid: { left: 44, right: 14, top: 52, bottom: 26, containLabel: true },
      tooltip: {},
      xAxis: merge({ type: 'category', data: cmp.displayTags, axisLabel: { color: p.mut, fontSize: 9.5, interval: 0 } }, axis(p)),
      yAxis: merge({ type: 'value', name: 'tok/s', nameTextStyle: { color: p.mut } }, axis(p)),
      series: [{
        name: '生成速率', type: 'bar', barMaxWidth: 34,
        data: (cmp.tokensPerSec || []).map(function (v, i) {
          return { value: v == null ? null : Math.round(v * 10) / 10, itemStyle: { color: pal[i], borderRadius: [4, 4, 0, 0] } };
        }),
      }],
    };
  }

  function buildCmpErrorOption(cmp, theme) {
    var p = palette(theme);
    var cats = cmp.errorCategories || [];
    if (!cats.length) {
      return { title: { text: '各渠道均无失败请求 ✓', textStyle: { color: p.mut, fontSize: 12 }, left: 'center', top: 'middle' } };
    }
    return {
      grid: { left: 44, right: 14, top: 52, bottom: 26, containLabel: true },
      tooltip: {},
      legend: legend(p),
      xAxis: merge({ type: 'category', data: cmp.displayTags, axisLabel: { color: p.mut, fontSize: 9.5, interval: 0 } }, axis(p)),
      yAxis: merge({ type: 'value' }, axis(p)),
      series: cats.map(function (name, j) {
        return {
          name: name, type: 'bar', stack: 'err', barMaxWidth: 34,
          itemStyle: { color: p.errCols[j % p.errCols.length] },
          data: (cmp.errorMatrix || []).map(function (row) { return row[j]; }),
        };
      }),
    };
  }

  // 同 tag 纵向趋势（FR-10.4）
  function buildCmpTrendOption(cmp, theme) {
    var p = palette(theme);
    var t = cmp.trend;
    if (!t) return null;
    return {
      grid: { left: 48, right: 48, top: 52, bottom: 26, containLabel: true },
      tooltip: { trigger: 'axis' },
      legend: legend(p),
      xAxis: merge({ type: 'category', data: t.dates }, axis(p)),
      yAxis: [
        merge({ type: 'value', name: 'ms / rpm', nameTextStyle: { color: p.mut } }, axis(p)),
        merge({ type: 'value', min: 0, max: 100, axisLabel: { color: p.mut, fontSize: 10, fontFamily: MONO, formatter: '{value}%' }, splitLine: { show: false } }, axis(p)),
      ],
      series: [
        { name: 'TTFT P99', type: 'line', data: (t.ttftP99 || []).map(function (v) { return v == null ? null : Math.round(v); }), symbol: 'circle', lineStyle: { color: p.gA, width: 2.2 }, itemStyle: { color: p.gA } },
        { name: '实际 RPM', type: 'line', data: (t.actualRpm || []).map(function (v) { return v == null ? null : Math.round(v); }), symbol: 'circle', lineStyle: { color: p.blue, width: 2 }, itemStyle: { color: p.blue } },
        { name: '成功率', type: 'line', yAxisIndex: 1, data: (t.successRate || []).map(function (v) { return v == null ? null : Math.round(v * 10) / 10; }), symbol: 'circle', lineStyle: { color: '#2fd4b2', width: 2 }, itemStyle: { color: '#2fd4b2' } },
      ],
    };
  }

  globalThis.SBCharts = {
    buildTtftHistOption: buildTtftHistOption,
    buildScatterOption: buildScatterOption,
    buildRateOption: buildRateOption,
    buildInflightOption: buildInflightOption,
    buildOutcomeOption: buildOutcomeOption,
    buildErrorPieOption: buildErrorPieOption,
    buildTokensOption: buildTokensOption,
    buildStreamVsOption: buildStreamVsOption,
    buildCmpTtftOverlayOption: buildCmpTtftOverlayOption,
    buildCmpPercentileOption: buildCmpPercentileOption,
    buildCmpRateOption: buildCmpRateOption,
    buildCmpTokenRateOption: buildCmpTokenRateOption,
    buildCmpErrorOption: buildCmpErrorOption,
    buildCmpTrendOption: buildCmpTrendOption,
    cmpPalette: cmpPalette,
  };
})();
