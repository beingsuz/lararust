<?php

namespace Cases;

class DestructLog
{
    public static array $log = [];
}

class PendingThing
{
    private bool $registered = false;

    public function __construct(private string $name)
    {
    }

    public function register()
    {
        $this->registered = true;
        DestructLog::$log[] = "register {$this->name}";
        return $this;
    }

    public function __destruct()
    {
        if (! $this->registered) {
            DestructLog::$log[] = "auto {$this->name}";
        }
    }
}

class Destructor
{
    private function make($n)
    {
        return new PendingThing($n);
    }

    public function run()
    {
        $this->make('a');
        $kept = $this->make('b');
        $this->make('c')->register();
        DestructLog::$log[] = 'mid';
        unset($kept);
        $x = new PendingThing('d');
        $x = null;
        return DestructLog::$log;
    }
}
