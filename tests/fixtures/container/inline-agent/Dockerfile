# A TEST image for the inline evaluator in the container tier: a glibc Linux with the fake `claude` of this folder and a Linux build of `rlt`
# (the hook is the image's own `rlt inline-hook`). The build context is this folder plus an `rlt` file: the Linux binary, built by the test's caller.
FROM debian:trixie-slim
COPY claude /usr/local/bin/claude
COPY rlt /usr/local/bin/rlt
RUN chmod 0755 /usr/local/bin/claude /usr/local/bin/rlt
