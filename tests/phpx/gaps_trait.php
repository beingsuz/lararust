<?php

namespace Cases;

trait Greets
{
    protected $greeting = 'hello';

    public function greet($name)
    {
        return $this->greeting . ' ' . $name . $this->suffix();
    }
}

class TraitCase
{
    use Greets;

    private function suffix()
    {
        return '!';
    }

    public function run()
    {
        return $this->greet('ada');
    }
}
