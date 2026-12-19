<?php

namespace App\Livewire\Probe;

use Livewire\Attributes\Locked;
use Livewire\Attributes\On;
use Livewire\Attributes\Url;
use Livewire\Component;

class Counter extends Component
{
    public int $count = 0;

    public string $name = '';

    public array $items = [];

    public ?int $age = null;

    public bool $flag = false;

    #[Locked]
    public string $locked = 'x';

    #[Url]
    public string $q = '';

    public function increment()
    {
        $this->count++;
    }

    public function add(string $item)
    {
        $this->items[] = $item;
    }

    public function rename(string $name)
    {
        $this->name = $name;

        return strlen($name);
    }

    public function notify()
    {
        $this->dispatch('notify', ['message' => 'hi']);
    }

    public function go()
    {
        $this->redirect('/x');
    }

    public function nav()
    {
        $this->redirect('/y', navigate: true);
    }

    public function runJs()
    {
        $this->js('alert(1)');
    }

    #[On('bump')]
    public function bump(int $by)
    {
        $this->count += $by;
    }

    public function updatedName($value)
    {
        $this->count += 100;
    }

    public function render()
    {
        return view('probe.counter')->layout('probe.layout');
    }
}
