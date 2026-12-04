export const examples = {
  routes: `// Find the shortest routes through a small city using Dijkstra's algorithm.
use std::cmp::Reverse;
use std::collections::BinaryHeap;

fn main() {
    let names = ["Harbor", "Market", "Station", "Park", "Museum", "Observatory"];
    let graph: &[&[Edge]] = &[
        &[Edge { to: 1, minutes: 2 }, Edge { to: 2, minutes: 7 }],
        &[Edge { to: 2, minutes: 2 }, Edge { to: 3, minutes: 8 }],
        &[Edge { to: 3, minutes: 1 }, Edge { to: 4, minutes: 9 }],
        &[Edge { to: 4, minutes: 3 }],
        &[],
        &[],
    ];

    for goal in [4, 5] {
        match shortest_route(graph, 0, goal) {
            Some(route) => {
                let path: Vec<&str> = route.stops.iter().map(|&stop| names[stop]).collect();
                println!("{} ({} min)", path.join(" -> "), route.minutes);
            }
            None => println!("{} -> {}: no route", names[0], names[goal]),
        }
    }
}

struct Edge {
    to: usize,
    minutes: u32,
}

struct Route {
    minutes: u32,
    stops: Vec<usize>,
}

fn shortest_route(graph: &[&[Edge]], start: usize, goal: usize) -> Option<Route> {
    let mut fastest = vec![None; graph.len()];
    let mut previous = vec![None; graph.len()];
    let mut queue = BinaryHeap::new();
    fastest[start] = Some(0);
    // BinaryHeap is a max-heap. Reverse makes it pop the lowest cost first.
    queue.push(Reverse((0u32, start)));

    while let Some(Reverse((minutes, stop))) = queue.pop() {
        if fastest[stop] != Some(minutes) {
            continue; // A better route replaced this queued entry.
        }
        if stop == goal {
            let mut stops = vec![goal];
            let mut cursor = goal;
            while cursor != start {
                cursor = previous[cursor]?;
                stops.push(cursor);
            }
            stops.reverse();
            return Some(Route { minutes, stops });
        }

        for edge in graph[stop] {
            let Some(candidate) = minutes.checked_add(edge.minutes) else {
                continue;
            };
            if fastest[edge.to].is_some_and(|known| known <= candidate) {
                continue;
            }
            fastest[edge.to] = Some(candidate);
            previous[edge.to] = Some(stop);
            queue.push(Reverse((candidate, edge.to)));
        }
    }
    None
}`,
  hello: `fn main() {
    println!("Hello from zust!");
}`,
  collections: `fn main() {
    let mut squares = Vec::new();
    for n in 1..=5 {
        squares.push(n * n);
    }
    println!("{:?}", squares);
}`,
  error: `fn main() {
    let count: u32 = true;
    println!("{}", count);
}`,
};
