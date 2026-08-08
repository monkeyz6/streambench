# 安全说明

## API Key 存储

API Key 仅保存在本机 SQLite 数据库中，不经过任何第三方服务器：

```
~/Library/Application Support/com.streambench.app/streambench.db
```

全方位的隐私保护已内置于产品：

- 界面显示与编辑使用掩码 / 密码态，列表页不展示完整 Key
- 测试日志、HTML 报告、CSV / JSONL 导出**永远不会包含 Key**（全文脱敏，
  baseUrl 默认脱敏为 `relay-a.••.com/v1` 形式）
- Key 不出现在任何运行日志中

## 问题反馈

发现任何问题欢迎通过 GitHub Issue 反馈，附脱敏后的复现步骤即可。
请勿在公开 Issue 中贴出真实 API Key、渠道 baseUrl 或数据库文件。
