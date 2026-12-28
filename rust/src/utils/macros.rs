#[macro_use]
mod test;

macro_rules! time_this {
    ($label:expr, $block:block) => {{
        use ::std::time::Instant;
        let start: Instant = Instant::now();
        let result = $block;
        ::tracing::debug!("{}: {:?}", $label, start.elapsed());
        result
    }};
}

#[macro_export]
macro_rules! now {
    ($var:ident) => {
        let $var: ::std::time::Instant = ::std::time::Instant::now();
    };
}

#[macro_export]
macro_rules! millis {
    ($t0:ident, $t1:ident) => {{
        use ::std::time::Instant;
        let t0: Instant = $t0;
        let t1: Instant = $t1;
        t1.duration_since(t0).as_millis()
    }};
}
