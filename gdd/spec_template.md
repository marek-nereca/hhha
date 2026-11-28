# System Specification

> Machine-readable, diff-friendly final state.
> Compare with `gdd/state.md` to see what remains: `diff gdd/spec.md gdd/state.md`
> **Rule**: every item here must be verifiable by a test or observable behavior.

---

## 1. System Context

### 1.1 Purpose

One paragraph describing what the system does and for whom.

### 1.2 Actors

| Actor | Type | Description |
|-------|------|-------------|
| _Name_ | Human user \| External system \| Background process | _Role in the system_ |

### 1.3 System Boundaries

What is inside this system vs. what is outside (external dependencies, future scope).

### 1.4 Architecture Model

_Only when the repo has `gdd/architecture/` (C4 model, LikeC4); otherwise omit this section._

The structure of the system — containers, components, interfaces and the calls between them — is modelled in `gdd/architecture/model.c4` (reference architecture, = this spec); implementation status per element and code not in the target in `gdd/architecture/status.c4` (current architecture, = `gdd/state.md`); per-task slices in `gdd/architecture/tasks.c4` (proposed architecture, = `gdd/tasks/`). Model elements reference the ids in this spec; behaviour and field-level API detail stay here.

| View | Level | Shows |
|------|-------|-------|
| `index` | Context | _Actors, the system, external systems_ |
| `containers` | Containers | _Deployable services and stores, labelled calls between them_ |
| `<container>` | Components | _Inside one service; interfaces with signatures_ |
| `asis` | Current | _What runs today: everything not `#planned`, plus `#extra` code not in the target_ |
| `gap` | Status | _Not yet `#implemented`, plus `#extra` to remove_ |
| `roadmap` | Proposed | _Whole system coloured by the milestone that delivers each element_ |
| `milestone_m<k>` | Proposed | _The system as it will look after each milestone in `gdd/tasks/PLAN.md`_ |
| `task_<stem>` | Proposed | _One per task file: the elements it delivers, with neighbours_ |

---

## 2. Functional Features

Each feature follows the same schema. Features map 1-to-1 with user-observable capabilities.
Use F-NN IDs so business rules and constraints can reference them.

### F-01: _Feature Name_

**Actor**: _Who initiates_
**Preconditions**: _What must be true before this can run_
**Trigger**: _What starts the feature (user action / event / schedule)_

**Behavior** (numbered steps, each observable or testable):
1. …
2. …
3. …

**Alternative flows**:
- _Condition_ → _What happens instead_

**Postconditions**:
- _What is guaranteed to be true after successful execution_
- _What is guaranteed after failure_

**Acceptance Criteria**:
- [ ] _Measurable criterion — includes numbers, not adjectives_
- [ ] _Edge case that must be handled_
- [ ] _Error case and expected outcome_

---

### F-02: _Feature Name_

_(repeat schema)_

---

## 3. Data Model

For each entity: every field with type, nullability, constraints, default, and any cross-field invariants.

### 3.1 Entity: _Name_

| Field | Type | Nullable | Constraints | Default |
|-------|------|----------|-------------|---------|
| id | UUID | No | PK | gen_random_uuid() |
| _field_ | _type_ | Yes \| No | _e.g. > 0, UNIQUE, FK_ | _value \| NULL_ |

**Invariants** (rules that must hold at all times for this entity):
- _e.g. `end_time > start_time` always_
- _e.g. `ftp_watts > 0` when not null_

**JSONB sub-schemas** (for JSONB fields — document shape and validation):

`field_name` shape:
```json
{
  "required_key": "type / allowed values",
  "optional_key?": "type"
}
```

Validation: _where and when this is validated (e.g. "validated at write time in service layer")_

---

### 3.2 Entity: _Name_

_(repeat schema)_

---

## 4. API Specification

Each endpoint: method, path, auth, request schema, response schemas (success + each error), and side effects.

### 4.1 _METHOD_ _/path_

**Auth**: Required \| None
**Request body** / **Query params**:

| Param | Type | Required | Validation |
|-------|------|----------|------------|
| _name_ | _type_ | Yes \| No | _rule_ |

**Response 200**:
```json
{ "_field_": "_type / example_" }
```

**Error responses**:

| Status | Condition | Body |
|--------|-----------|------|
| 400 | _validation failure_ | `{"detail": "..."}` |
| 404 | _resource not found_ | `{"detail": "..."}` |
| 503 | _downstream unavailable_ | `{"detail": "..."}` |

**Side effects** (DB writes, external calls, events emitted):
- _e.g. Creates Activity row_
- _e.g. Enqueues analysis job_

---

### 4.2 _METHOD_ _/path_

_(repeat schema)_

---

## 5. Business Rules

Named, ID'd rules referenced by features, services, and constraints.
A business rule is a domain invariant — it applies regardless of which code path is taken.

| ID | Rule | Enforced In |
|----|------|-------------|
| BR-01 | _State the rule precisely, no ambiguity_ | _Service / DB constraint / API layer_ |
| BR-02 | … | … |

---

## 6. Service Behavior

Algorithms and decision logic that are complex enough to need specification.
Each service section describes: inputs, outputs, algorithm, and edge cases.

### 6.1 _Service Name_

**Input**: _types and source_
**Output**: _types_

**Algorithm**:
```
step-by-step or pseudocode
```

**Edge cases**:
- _Condition_ → _Behavior_
- _Missing data_ → _Fallback_

**Invariants**:
- _What this service must never do (cross-reference BR-NN if applicable)_

---

### 6.2 _Service Name_

_(repeat schema)_

---

## 7. Quality Attributes

Measurable, testable non-functional requirements. "Fast" is not a quality attribute. "p95 < 500 ms measured by load test" is.

### 7.1 Performance

| Scenario | Target | How Measured |
|----------|--------|--------------|
| _e.g. API p95 latency (non-LLM endpoints)_ | _< 500 ms_ | _Load test / integration test with timing_ |

### 7.2 Reliability

| Scenario | Target | Recovery Behavior |
|----------|--------|-------------------|
| _e.g. External API transient failure_ | _Max N retries with backoff_ | _Error returned to caller after final retry_ |

### 7.3 Security

| Requirement | Implementation |
|-------------|----------------|
| _e.g. Secrets never committed to code_ | _Env vars only_ |

### 7.4 Data Integrity

| Requirement | Rule |
|-------------|------|
| _e.g. Duplicate entities_ | _Rejected by UNIQUE constraint on field X_ |
| _e.g. Partial failure_ | _Transaction rolled back; no partial writes_ |

### 7.5 Observability

| Requirement | Implementation |
|-------------|----------------|
| _e.g. All LLM calls_ | _Logged with model, tokens used, latency_ |
| _e.g. Parse failures_ | _Diagnostic row persisted with error detail_ |

---

## 8. System Constraints

Hard constraints — non-negotiable, cannot be traded off for other goals.
Distinguish from quality attributes: a constraint is binary (met or not met), a quality attribute is a spectrum.

| ID | Constraint | Rationale |
|----|------------|-----------|
| SC-01 | _e.g. Must use PostgreSQL 15_ | _Technology decision_ |
| SC-02 | _e.g. Single-user in v1_ | _Scope constraint_ |
| SC-03 | _e.g. No scheduled cron in v1_ | _Operational decision_ |
| SC-04 | _e.g. GDPR: user can export and delete all data_ | _Legal / compliance_ |

---

## 9. External Interface Specifications

For each external system: auth, data exchanged, failure behavior, and known limits.

### 9.1 _External System Name_

| Property | Value |
|----------|-------|
| Auth method | _e.g. OAuth 2.0_ |
| Rate limits | _e.g. 100 req/min; exponential backoff on 429_ |
| Data exchanged | _What we send / what we receive_ |
| Failure behavior | _What the system does when this dependency is unavailable_ |
| Known gaps | _e.g. Health endpoints require separate scope — spike needed_ |

---

### 9.2 _External System Name_

_(repeat schema)_

---

## 10. Error Catalog

Every named error condition: what triggers it, what the system does, and what the user sees.

| ID | Trigger | System Behavior | User-Visible Message |
|----|---------|-----------------|----------------------|
| ERR-01 | _e.g. OAuth token expired_ | _Trigger re-auth flow_ | _"Connection expired — reconnect"_ |
| ERR-02 | _e.g. LLM returns invalid JSON_ | _Persist diagnostic row; do not leave entity in broken state_ | _"Analysis unavailable"_ |
| ERR-03 | _e.g. External API timeout_ | _Retry N times; log on final failure_ | _"Service temporarily unavailable"_ |

---

## 11. Glossary

| Term | Definition |
|------|-----------|
| _Term_ | _Precise definition — no synonyms, no ambiguity_ |
