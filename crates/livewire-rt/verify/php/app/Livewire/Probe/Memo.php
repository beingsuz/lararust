<?php

namespace App\Livewire\Probe;

use Livewire\Attributes\Computed;
use Livewire\Component;

class Memo extends Component
{
    public int $calls = 0;

    public int $base = 1;

    #[Computed]
    public function doubled()
    {
        $this->calls++;

        return $this->base * 2;
    }

    public function bump()
    {
        $this->base++;
        $before = $this->doubled;
        unset($this->doubled);
        $this->base += $before;
    }

    public function peek()
    {
        return $this->doubled + $this->doubled;
    }

    public function render()
    {
        return view('probe.memo')->layout('probe.layout');
    }
}
