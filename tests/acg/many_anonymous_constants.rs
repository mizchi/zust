fn main() {
    let keys = [
        "key00", "key01", "key02", "key03", "key04", "key05", "key06", "key07", "key08", "key09",
        "key10", "key11", "key12", "key13", "key14", "key15", "key16", "key17", "key18", "key19",
        "key20", "key21", "key22", "key23", "key24", "key25", "key26", "key27", "key28", "key29",
        "key30", "key31", "key32", "key33", "key34", "key35", "key36", "key37", "key38", "key39",
        "key09", "key23",
    ];
    let first: &'static [&str] = &["one", "two"];
    let second: &'static [&str] = &["six", "ten"];
    let same: &'static [&str] = &["one", "two"];
    println!("{} {} {} {}", keys[9], keys[39], keys[40], keys[41]);
    println!("{:?} {:?} {:?}", first, second, same);
}
