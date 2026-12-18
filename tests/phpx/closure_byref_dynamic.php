<?php

namespace Cases;

class ClosureByrefDynamic
{
    private function trigger(array $middlewares)
    {
        return function (&$forward = null, ...$extras) use ($middlewares) {
            foreach ($middlewares as $finisher) {
                if ($finisher === null) continue;
                $finisher = is_array($finisher) ? end($finisher) : $finisher;
                $result = $finisher($forward, ...$extras);
                $forward = $result ?? $forward;
            }
            return $forward;
        };
    }

    public function run()
    {
        $key = 'k1';
        $mw = [
            function (&$html) use ($key) {
                $html = $html . " key=$key";
            },
            fn ($html) => strtoupper($html),
        ];
        $finish = $this->trigger($mw);
        $html = '<div>';
        $out = $finish($html);
        $inc = function (&$n) { $n++; };
        $count = 1;
        $inc($count);
        $f = 'Cases\\byrefHelper';
        return [$out, $html, $count];
    }
}
