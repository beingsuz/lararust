<?php

namespace Cases;

class Forwarder
{
    protected function increment($by)
    {
        return "inc:$by";
    }

    private function secret()
    {
        return 'secret';
    }

    public function __call($method, $args)
    {
        return "call:$method:" . implode(',', $args);
    }

    public function viaThis()
    {
        return [$this->increment(2), $this->secret()];
    }
}

class Strict
{
    protected function hidden()
    {
        return 'h';
    }
}

class MethodAccess
{
    public function run()
    {
        $f = new Forwarder();
        $out = [$f->increment(1), $f->secret(), $f->viaThis()];
        try {
            (new Strict())->hidden();
        } catch (\Error $e) {
            $out[] = $e->getMessage();
        }
        return $out;
    }
}
