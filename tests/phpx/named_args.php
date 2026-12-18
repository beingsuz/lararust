<?php

namespace Cases;

class Builder2
{
    public array $seen = [];

    public function __construct(public string $base = 'b', public int $port = 80)
    {
    }

    public function withRouting(?\Closure $using = null, $web = null, $api = null, $commands = null, string $prefix = 'api')
    {
        $this->seen = [$using === null, $web, $api, $commands, $prefix];
        return $this;
    }

    public static function make(string $a = 'x', string $b = 'y', ...$rest)
    {
        return [$a, $b, $rest];
    }
}

class NamedArgs
{
    public function run()
    {
        $b = new Builder2(port: 8080);
        $b->withRouting(web: 'web.php', commands: 'console.php');
        $result = [$b->base, $b->port, $b->seen, Builder2::make(b: 'B'), Builder2::make('A', b: 'B2'), $b->withRouting(...['using' => null], web: 'w2')->seen];
        try {
            $b->withRouting(nope: 1);
        } catch (\Error $e) {
            $out = $e->getMessage();
        }
        return [$result, $out];
    }
}
