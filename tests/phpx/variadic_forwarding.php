<?php

namespace Cases;

function onceWrap($fn)
{
    $hasRun = false;

    return function (...$params) use ($fn, &$hasRun) {
        if ($hasRun) return;

        $hasRun = true;

        return $fn(...$params);
    };
}

class VariadicBus
{
    private $listeners = [];

    public function on($name, $callback)
    {
        $this->listeners[$name][] = $callback;
    }

    public function trigger(string $name, ...$params)
    {
        $out = [];
        foreach ($this->listeners[$name] ?? [] as $callback) {
            $out[] = $callback(...$params);
        }
        return $out;
    }
}

class VariadicForwarding
{
    public function run()
    {
        $bus = new VariadicBus();
        $handler = onceWrap(function ($target, $view, $data) {
            return [get_class($target), $view, $data];
        });
        $bus->on('render', $handler);
        $bus->on('render', fn (...$a) => count($a));
        return [$bus->trigger('render', $this, 'v', ['d' => 1]), $bus->trigger('render', $this, 'w', [])];
    }
}
