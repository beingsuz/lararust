<?php

namespace Cases;

class NamedRecord
{
    public function __construct(
        public readonly string $channel,
        public readonly string $message,
        public readonly array $context = [],
        public array $extra = [],
    ) {
    }

    public function with(mixed ...$args): self
    {
        foreach (['message', 'context', 'channel', 'extra'] as $prop) {
            $args[$prop] ??= $this->{$prop};
        }

        return new self(...$args);
    }
}

function collectNamed(...$args)
{
    return $args;
}

class NamedVariadicSpread
{
    public function run()
    {
        $r = new NamedRecord(message: 'm', channel: 'c', context: ['a' => 1]);
        $w = $r->with(message: 'changed');
        $x = $r->with(extra: ['e'], context: []);
        return [
            [$w->channel, $w->message, $w->context, $w->extra],
            [$x->channel, $x->message, $x->context, $x->extra],
            collectNamed(1, 2, k: 3),
            collectNamed(...['a' => 1, 'b' => 2]),
        ];
    }
}
