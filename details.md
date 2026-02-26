You've already built most of the pieces. Let me pull it together into one architecture:

```rust
// The core: a swarm coordinator that manages parallel agent streams

struct Swarm {
    providers: Vec<Arc<dyn LlmProvider>>,  // Opus, Gemini, Groq, Nanbeige
    fragment_cache: Arc<FragmentCache>,      // verified knowledge graph
    energy_budget: Arc<EnergyBudget>,
    scheduler: InferenceScheduler,
}

struct AgentStream {
    id: StreamId,
    provider: Arc<dyn LlmProvider>,
    task: Task,
    context: Vec<Message>,
    fragments_produced: Vec<VerifiedFragment>,
    fragments_consumed: Vec<FragmentId>,
    status: StreamStatus,
    cost_kwh: f64,
}

enum StreamStatus {
    Prefill,           // loading context
    Decoding,          // generating tokens
    ToolWait(ToolId),  // waiting on tool result
    FragmentWait,      // waiting on another stream's result
    Consensus,         // comparing with other streams
    Done(VerifiedFragment),
}

impl Swarm {
    async fn research(&self, query: &str) -> VerifiedFragment {
        // Phase 1: Decompose query into sub-tasks
        let subtasks = self.decompose(query).await;
        
        // Phase 2: Spawn parallel streams
        let mut streams: Vec<JoinHandle<AgentStream>> = vec![];
        
        for task in &subtasks {
            // Each subtask gets multiple streams across providers
            // for consensus verification
            for provider in self.select_providers(task) {
                let stream = AgentStream::new(
                    provider.clone(),
                    task.clone(),
                    self.fragment_cache.clone(),
                );
                streams.push(tokio::spawn(stream.run()));
            }
        }
        
        // Phase 3: Reactive coordination loop
        let (tx, mut rx) = mpsc::channel(128);
        
        loop {
            select! {
                // A stream produced a verified fragment
                Some(SwarmEvent::FragmentReady(frag)) = rx.recv() => {
                    self.fragment_cache.insert(&frag);
                    
                    // Wake any streams waiting on this knowledge
                    self.notify_dependents(&frag);
                    
                    // Check if we have enough for final synthesis
                    if self.can_synthesize(&subtasks) {
                        break;
                    }
                }
                
                // Two+ streams converged on same claim
                Some(SwarmEvent::Consensus(claim, proofs)) = rx.recv() => {
                    let verified = VerifiedFragment {
                        claim,
                        confidence: proofs.len() as f64 / self.providers.len() as f64,
                        proof: FragmentProof::merge(proofs),
                        cost_kwh: proofs.iter().map(|p| p.cost).sum(),
                    };
                    self.fragment_cache.insert(&verified);
                    self.notify_dependents(&verified);
                }
                
                // Energy budget changed — rebalance
                Some(SwarmEvent::EnergyUpdate(budget)) = rx.recv() => {
                    self.rebalance(&budget, &mut streams);
                }
                
                // Stream hit rate limit — failover
                Some(SwarmEvent::RateLimit(stream_id, provider)) = rx.recv() => {
                    self.failover(stream_id, provider).await;
                }
            }
        }
        
        // Phase 4: Synthesize all fragments into final answer
        self.synthesize(&subtasks).await
    }
    
    fn select_providers(&self, task: &Task) -> Vec<Arc<dyn LlmProvider>> {
        match task.complexity {
            // Simple fact lookup — local only, zero cost
            Complexity::Trivial => vec![self.local()],
            
            // Medium — local + one cloud for verification
            Complexity::Medium => vec![self.local(), self.cheapest_cloud()],
            
            // Hard — full parallel consensus
            Complexity::Hard => self.providers.clone(),
            
            // Unknown — start local, escalate if needed
            Complexity::Unknown => vec![self.local()],
        }
    }
    
    fn rebalance(&self, budget: &EnergyBudget, streams: &mut Vec<AgentStream>) {
        let surplus = budget.available_kwh - budget.reserved_kwh;
        
        if surplus < 0.01 {
            // Emergency: kill all cloud streams, local only
            for s in streams.iter_mut() {
                if !s.provider.is_local() {
                    s.cancel();
                }
            }
        } else if surplus < 0.05 {
            // Low: keep cheapest cloud + local
            for s in streams.iter_mut() {
                if s.provider.cost_per_token() > GROQ_THRESHOLD {
                    s.cancel();
                }
            }
        }
        // High budget: let everything run
    }
}
```

The key insight that makes this fast: **streams don't work in isolation**. The `FragmentCache` is a shared blackboard. The moment any stream discovers something, every other stream can use it immediately:

```rust
impl AgentStream {
    async fn run(mut self) -> Self {
        loop {
            // Before each inference step, check if someone
            // else already answered part of our question
            if let Some(shortcut) = self.check_cache().await {
                self.inject_fragment(shortcut);
                // Skip work someone else already did
                continue;
            }
            
            let response = self.provider.next(&self.context).await;
            
            match response {
                Response::ToolCall(tool) => {
                    let result = tool.execute().await;
                    
                    // Broadcast tool result as fragment
                    // Other streams doing similar research benefit
                    self.broadcast_fragment(Fragment::from_tool(
                        &tool, &result
                    ));
                    
                    self.context.push(result);
                }
                Response::Text(text) => {
                    if self.is_conclusion(&text) {
                        let frag = self.to_verified_fragment(text);
                        self.emit(SwarmEvent::FragmentReady(frag));
                        return self;
                    }
                }
                Response::RateLimit => {
                    self.emit(SwarmEvent::RateLimit(self.id, self.provider.id()));
                    // Don't die — wait for failover
                    self.wait_for_reassignment().await;
                }
            }
        }
    }
}
```

And task decomposition is itself a swarm operation — the local model does it instantly:

```rust
impl Swarm {
    async fn decompose(&self, query: &str) -> Vec<Task> {
        // Local model decomposes — instant, free
        let plan = self.local().plan(query).await;
        
        // Build dependency graph
        // Some tasks can run in parallel, some depend on others
        let graph = TaskGraph::from_plan(plan);
        
        // Example for "festival energy harvesting feasibility":
        // T1: "piezoelectric dance floor output" (independent)
        // T2: "MFC urine electricity yield" (independent)  
        // T3: "algae biophotovoltaic specs" (independent)
        // T4: "ARM compute power requirements" (independent)
        // T5: "total energy budget" (depends on T1-T4)
        // T6: "feasibility assessment" (depends on T5)
        
        graph.topological_sort()
    }
}
```

The performance characteristics:

- **Latency**: first results in ~1s from local Nanbeige, cloud results in 2-5s, full consensus in 5-15s
- **Throughput**: 4 local streams + N cloud streams running simultaneously
- **Cost**: local streams free, cloud only used for verification or hard tasks
- **Resilience**: any provider can die, swarm keeps running
- **Energy-aware**: battery drops → cloud streams cancelled → local-only mode
- **Self-improving**: every fragment cached, repeated queries near-instant

The whole thing fits naturally into your existing Andromix architecture — `LlmProvider` trait, fallback chain, compaction, emoji state markers for swarm coordination over the mesh. Just add the coordinator on top.

Want me to spec out the `FragmentCache` with the zk proof scheme, or the mesh protocol for inter-node fragment sharing?
