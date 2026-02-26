# Agent Teams Examples

## Basic Agent Teams Usage

### 1. Create a Controlled Session

Create a new Andromix session that can be controlled by the current session:

```json
{
  "operation": "create_session",
  "system_prompt": "You are a specialized code reviewer. Focus on security and performance analysis."
}
```

### 2. Create an Agent Team

Form an agent team with the current agent as the lead:

```json
{
  "operation": "create_team",
  "project_name": "Web Application Security Review",
  "working_directory": "/path/to/project"
}
```

### 3. Add Teammates

Add other agents to your team:

```json
{
  "operation": "add_teammate",
  "teammate_id": "agent-uuid-here"
}
```

### 4. Create and Manage Tasks

Create tasks for the team:

```json
{
  "operation": "create_task",
  "title": "Review authentication middleware",
  "description": "Analyze the auth middleware for security vulnerabilities and performance bottlenecks",
  "priority": "high",
  "complexity": "medium",
  "dependencies": []
}
```

Get the next available task:

```json
{
  "operation": "get_next_task",
  "agent_id": "current-agent-id"
}
```

Complete a task:

```json
{
  "operation": "complete_task",
  "task_id": "1",
  "agent_id": "current-agent-id"
}
```

### 5. Team Communication

Send messages to teammates:

```json
{
  "operation": "send_message",
  "to": "teammate-agent-id",
  "message": "Found critical security issue in the login handler",
  "type": "escalation"
}
```

Get messages:

```json
{
  "operation": "get_messages"
}
```

### 6. Team Status

Check team status and statistics:

```json
{
  "operation": "get_team_status"
}
```

### 7. Session Management

List active controlled sessions:

```json
{
  "operation": "list_sessions"
}
```

Terminate a controlled session:

```json
{
  "operation": "terminate_session",
  "session_id": "session-uuid-here"
}
```

## Advanced Usage

### Multi-Agent Code Review Workflow

1. **Lead Agent**: Creates team and assigns code review tasks
2. **Security Specialist**: Reviews for vulnerabilities
3. **Performance Analyst**: Analyzes for bottlenecks
4. **Documentation Reviewer**: Ensures code is well-documented

Example conversation:

```
User: "Please review this codebase using a team approach"

Lead Agent: Creates team and spawns specialist agents
  - SessionControl: create_team
  - SessionControl: create_session (for security specialist)
  - SessionControl: create_session (for performance analyst)
  - SessionControl: create_task (multiple review tasks)

Security Specialist: Gets security-focused tasks
  - SessionControl: get_next_task
  - Reviews code for vulnerabilities
  - SessionControl: send_message (reports findings)

Performance Analyst: Gets performance tasks
  - SessionControl: get_next_task
  - Analyzes bottlenecks
  - SessionControl: send_message (shares analysis)

Lead Agent: Synthesizes results
  - SessionControl: get_messages
  - Combines findings from all teammates
  - Provides comprehensive review to user
```

### Recursion Safety

- Maximum depth: 4 levels (prevent runaway recursion)
- Automatic detection of circular dependencies
- Environment variables track parent-child relationships:
  - `ANDROMIX_CONTROLLED=true`
  - `ANDROMIX_PARENT_ID=parent-agent-id`
  - `ANDROMIX_DEPTH=2`

### IPC Communication

- Unix Domain Sockets for low-latency communication
- JSON message protocol for structured data exchange
- Automatic cleanup of socket files on termination
- Heartbeat mechanism for health monitoring

## Safety Features

1. **Recursion Depth Limiting**: Prevents infinite nested sessions
2. **Session Lifecycle Management**: Automatic cleanup of terminated sessions
3. **Resource Monitoring**: Track token usage across team members
4. **Error Isolation**: Failures in one agent don't affect others
5. **Graceful Degradation**: System continues operating if some agents fail

## REPL Commands

- `/teams` - Show Agent Teams status
- `/help` - Shows Agent Teams capabilities and current depth
- Regular tool usage through natural language or JSON